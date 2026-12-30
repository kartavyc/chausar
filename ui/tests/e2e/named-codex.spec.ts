import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { Choices, Provider, Workspace } from "../../src/contracts";
import { codexStandIn } from "./codex-program";
import { startEngine } from "./engine";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

// The desktop bootstrap contains a temporary owner token. Keep it out of traces.
test.use({ trace: "off" });

for (const language of ["en", "hi"]) {
  test(
    "a second Codex sign-in can be cancelled, resumed and chosen separately in " + language,
    async ({ page }, info) => {
      test.setTimeout(90_000);

      const hi = language === "hi";
      const home = mkdtempSync(join(tmpdir(), "named-codex-"));
      const bin = join(home, "bin");
      mkdirSync(bin);
      writeFileSync(join(bin, "codex"), codexStandIn(home), { mode: 0o755 });
      const read = (file: string) =>
        existsSync(join(home, file)) ? readFileSync(join(home, file), "utf8") : "";
      const write = (file: string, value: unknown) => writeFileSync(join(home, file), JSON.stringify(value));
      const app = await startEngine(testPort(165 + info.workerIndex), {
        ui,
        env: {
          HOME: home,
          CHAUSAR_KEY: "file",
          PATH: bin + ":/usr/bin:/bin",
          SHELL: "/bin/sh",
          CODEX_HOME: join(home, "unused"),
        },
      }).catch((e) => {
        rmSync(home, { recursive: true, force: true });
        throw e;
      });
      try {
        const workspace = async (name: string) =>
          ((await app.call("workspaces.create", { name, kind: "business" })) as Workspace).id;
        const ws = await workspace("Ink Studio");
        const other = await workspace("Kite Works");
        const list = async (where = ws) => (await app.call("providers.list", {}, where)) as Provider[];
        const choice = async () => ((await app.call("providers.choices", {}, ws)) as Choices).default;
        write("codex.json", { email: "asha@example.test", models: ["ink"], used: 27 });
        await app.call("providers.detect", { id: "codex" }, ws);
        const { host, origin } = new URL(app.url);
        await page.route(/.*/, (route) =>
          new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
        );
        await page.routeWebSocket(
          (url) => url.protocol !== "ws:" || url.host !== host,
          (socket) => socket.close(),
        );
        await page.setViewportSize({ width: hi ? 390 : 1380, height: 900 });
        await page.addInitScript(
          ({ url, token, ws, language }) => {
            if (location.origin !== url) return;
            Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
            const key = "chausar.window-workspace." + location.host;
            if (!sessionStorage.getItem(key)) sessionStorage.setItem(key, ws);
            localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [ws] }));
          },
          { url: app.url, token: app.token, ws, language },
        );
        const settings = app.url + "/settings/ai?show=ai-accounts";
        await page.goto(settings);
        const second = "Codex · Studio";
        const row = (name: string) =>
          page.getByRole("listitem").filter({
            has: page.getByRole("button", {
              name: hi ? name + " के लिए और" : "More for " + name,
              exact: true,
            }),
          });
        const dialog = page.getByRole("dialog");
        const option = (name: string) => page.getByRole("option", { name, exact: true });
        const sign = async (name: string, resume = false) => {
          await page
            .getByRole("button", { name: (hi ? "साइन इन करें" : "Sign in") + " " + name, exact: true })
            .click();
          await expect(dialog).toContainText(name);
          const agree = dialog.getByRole("button", {
            name: hi ? "सहमति दें और साइन इन करें" : "Agree and sign in",
            exact: true,
          });
          if (resume) {
            await expect(dialog).toContainText(hi ? "नाम सहेज लिया है" : "Your label is saved");
            await agree.click();
          }
          if (hi && name === second && !resume) return;
          await expect(dialog.getByRole("link")).toHaveAttribute("href", /^https:\/\/auth\.openai\.com\//);
        };
        await sign("Codex");
        write("codex.signed", true);
        await expect(dialog).toBeHidden();
        await expect(row("Codex")).toContainText("asha@example.test");
        const usual = page.locator("#setting-default-ai");
        const ai = usual.getByRole("combobox", { name: "AI", exact: true });
        const model = usual.getByRole("combobox", { name: hi ? "मॉडल" : "Model", exact: true });
        await model.click();
        await option("INK").click();
        const original = { provider_id: "codex", model: "ink" };
        await expect.poll(choice).toMatchObject(original);
        const enterLabel = async (label: string) => {
          const name = hi ? "खाता जोड़ें" : "Add account";
          await page.getByRole("button", { name, exact: true }).click();
          await dialog.getByRole("combobox", { name: hi ? "AI सेवा" : "AI service" }).click();
          await option(hi ? "ChatGPT के साथ Codex" : "Codex with ChatGPT").click();
          await dialog.getByRole("textbox").fill(label);
        };
        await enterLabel("Studio");
        await dialog.getByRole("button", { name: hi ? "खाता जोड़ें" : "Add account", exact: true }).click();
        await expect(dialog).toBeHidden();
        const id = (await list()).find((p) => p.name === second)!.id;
        write(id + ".json", { email: "ira@example.test", models: ["silk"], used: 61 });
        if (hi) write(id + ".hold", true);
        await sign(second);
        await expect.poll(() => read(id + ".starts")).toBe("x");
        await dialog.getByRole("button", { name: hi ? "रद्द करें" : "Cancel", exact: true }).click();
        if (hi) {
          await expect(dialog.getByText("साइन इन रोका जा रहा है")).toBeVisible();
          rmSync(join(home, id + ".hold"));
        }
        await expect(dialog).toBeHidden();
        await expect.poll(() => read(id + ".cancelled")).toBe("x");
        expect(read(id + ".asked")).toBe("");
        await page.reload();
        await expect(
          page.getByRole("region", { name: hi ? "साइन इन पूरा करें" : "Finish signing in" }),
        ).toContainText(second);
        await expect(row(second).getByRole("switch")).toHaveCount(0);
        await expect(row(second).getByRole("link")).toHaveCount(0);
        expect(await choice()).toMatchObject(original);
        await enterLabel("  sTUDIO  ");
        await expect(dialog).toContainText(second);
        await page.screenshot({ path: info.outputPath("duplicate.png") });
        await expect(dialog).toContainText(hi ? "नाम सहेजा" : "label is saved");
        await dialog
          .getByRole("button", { name: hi ? "मौजूदा खाता दिखाएँ" : "Show existing account", exact: true })
          .click();
        expect((await list()).filter((p) => p.codex_account).map((p) => p.id)).toEqual([id]);
        await expect(row(second)).toBeInViewport();
        await sign(second, true);
        write(id + ".signed", true);
        await expect(dialog).toBeHidden();
        const account = row(second);
        await expect(account).toContainText("ira@example.test");
        await expect(account).toContainText(hi ? "39% बाकी" : "39% left");
        await account.scrollIntoViewIfNeeded();
        await page.screenshot({ path: info.outputPath("review.png") });
        await expect(account.getByRole("link")).toHaveCount(0);
        const allow = account.getByRole("switch");
        const grant = async () => {
          await allow.click();
          await expect(dialog).toContainText("Ink Studio");
          await expect(dialog).toContainText("ira@example.test");
          await dialog
            .getByRole("button", { name: hi ? "इस कारोबार के लिए अनुमति दें" : "Allow for this business" })
            .click();
          await expect(allow).toBeChecked();
        };
        await grant();
        expect(await choice()).toMatchObject(original);
        const draft = dialog.getByRole("combobox", { name: hi ? "मॉडल" : "Model", exact: true });
        const save = dialog.getByRole("button", { name: hi ? "डिफ़ॉल्ट बनाएँ" : "Set as default", exact: true });
        const pick = account.getByRole("button", { name: hi ? /डिफ़ॉल्ट के लिए चुनें/ : /Choose as default/ });
        if (!hi) {
          // Another window turns the connection off here during review.
          await pick.click();
          await expect(save).toBeEnabled();
          await app.call("providers.allow_work", { id, allowed: false }, ws);
          await expect(dialog.getByRole("alert")).toContainText("Choose again");
          await expect(save).toHaveCount(0);
          await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
          await expect(account.getByRole("link")).toHaveCount(0);
          await grant();
        }
        await pick.click();
        await expect(dialog).toContainText("ira@example.test");
        await draft.click();
        await option("SILK").click();
        await dialog.getByRole("button", { name: hi ? "रद्द करें" : "Cancel", exact: true }).click();
        expect(await choice()).toMatchObject(original);
        await ai.click();
        await expect(option(second)).toContainText("ira@example.test");
        await option(second).click();
        await expect(dialog).toContainText("ira@example.test");
        await draft.click();
        await expect(option("INK")).toHaveCount(0);
        await option("SILK").click();
        expect(await choice()).toMatchObject(original);
        await page.screenshot({ path: info.outputPath("choice.png") });
        await save.click();
        await expect.poll(choice).toMatchObject({ provider_id: id, model: "silk" });
        await page.reload();
        await expect(model).toHaveText("SILK");
        await account.getByRole("link", { name: /ira@example.test/ }).click();
        const limits = page.getByRole("region", { name: hi ? "प्लान की सीमाएँ" : "Plan limits" });
        await expect(limits).toContainText(second);
        await expect(limits).not.toContainText("asha@example.test");
        await expect(limits.getByRole("meter")).toHaveAttribute("aria-valuenow", "39");
        write(id + ".json", { email: "ira@example.test", models: ["silk"], used: 68 });
        await limits.getByRole("button", { name: hi ? "सीमाएँ फिर जाँचें" : "Refresh limits" }).click();
        await expect(limits.getByRole("meter")).toHaveAttribute("aria-valuenow", "32");
        expect(new URL(page.url()).searchParams.get("provider")).toBe(id);
        expect((await list(other)).find((p) => p.id === id)?.works_here).toBe(false);
        const usageUrl = page.url();
        const switchWorkspace = async (name: string, w: string) => {
          if (hi) {
            await page.evaluate(
              (w) => sessionStorage.setItem("chausar.window-workspace." + location.host, w),
              w,
            );
          } else {
            await page.getByRole("button", { name: /^Workspace: / }).click();
            await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
            await expect(page.getByRole("button", { name: "Workspace: " + name, exact: true })).toBeVisible();
          }
        };
        await switchWorkspace("Kite Works", other);
        if (hi) await page.reload();
        else await page.goto(usageUrl);
        await expect(
          page.getByRole("alert").filter({ hasText: hi ? "उपलब्ध नहीं" : "unavailable" }),
        ).toBeVisible();
        await page.goto(settings);
        await expect(account.getByRole("switch")).not.toBeChecked();
        await expect(account.getByRole("link")).toHaveCount(0);
        await expect(model).toBeDisabled();
        await switchWorkspace("Ink Studio", ws);
        await page.goto(settings);
        await ai.click();
        await expect(option("Codex")).toContainText("asha@example.test");
        await option("Codex").click();
        await expect(dialog).toContainText("asha@example.test");
        await draft.click();
        await expect(option("SILK")).toHaveCount(0);
        await option("INK").click();
        await save.click();
        await expect.poll(choice).toMatchObject(original);
        await app.kill();
        await app.restart();
        await page.reload();
        await expect(ai).toHaveText("Codex");
        await expect(model).toHaveText("INK");
        await expect(allow).toBeChecked();
        await row("Codex")
          .getByRole("link", { name: /asha@example.test/ })
          .click();
        await expect(limits.getByRole("meter")).toHaveAttribute("aria-valuenow", "73");
        await expect(limits).not.toContainText("ira@example.test");
        expect(new URL(page.url()).searchParams.get("provider")).toBe("codex");
        for (const key of ["codex", id]) {
          expect(read(key + ".home")).toBe(join(app.home, "programs", key, "home"));
          expect(read(key + ".asked")).toBe("x");
        }
        expect(read("codex.starts")).toBe("x");
        expect(read("codex.cancelled")).toBe("");
        expect(read(id + ".starts")).toBe("xx");
      } finally {
        await app.kill();
        app.stop();
        rmSync(home, { recursive: true, force: true });
      }
    },
  );
}
