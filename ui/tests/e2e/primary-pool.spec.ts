import { expect, test } from "@playwright/test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Agent, Provider, Workspace } from "../../src/contracts";
import { codexStandIn } from "./codex-program";
import { startEngine } from "./engine";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
test.use({ trace: "off" });

for (const language of ["en", "hi"]) {
  test("owner chooses the eligible accounts for new chats in " + language, async ({ page }, info) => {
    const hi = language === "hi";
    const home = mkdtempSync(join(tmpdir(), "pool-"));
    const bin = join(home, "bin");
    mkdirSync(bin);
    writeFileSync(join(bin, "codex"), codexStandIn(home), { mode: 0o755 });
    const app = await startEngine(testPort(95 + info.workerIndex), {
      ui,
      env: { HOME: home, PATH: bin + ":/usr/bin:/bin", SHELL: "/bin/sh", CHAUSAR_KEY: "file" },
    }).catch((e) => {
      rmSync(home, { recursive: true, force: true });
      throw e;
    });
    try {
      const ws = (
        (await app.call("workspaces.create", { name: "Ink Studio", kind: "business" })) as Workspace
      ).id;
      const connect = async (id: string, email: string, used: number) => {
        writeFileSync(join(home, id + ".json"), JSON.stringify({ email, used }));
        writeFileSync(join(home, id + ".signed"), "yes");
        const p = (await app.call("providers.connect", { id }, ws)) as Provider;
        expect(p.state).toBe("ready");
        const account = ((await app.call("providers.list", {}, ws)) as Provider[]).find((p) => p.id === id)!;
        await app.call("providers.allow_work", { id, allowed: true, reviewed: account.work_revision }, ws);
      };
      await connect("codex", "asha@example.test", 83);
      const second = (await app.call(
        "providers.add",
        { codex_account: true, name: "Studio" },
        ws,
      )) as Provider;
      await connect(second.id, "ira@example.test", 15);
      const agent = (await app.call("agents.lead", {}, ws)) as Agent;
      const asked = (id: string) => readFileSync(join(home, id + ".asked"), "utf8").length;
      const baseline = [asked("codex"), asked(second.id)] as const;
      const { origin } = new URL(app.url);
      await page.route(/.*/, (r) =>
        new URL(r.request().url()).origin === origin ? r.continue() : r.abort(),
      );
      await page.addInitScript(
        ({ url, token, ws, language }) => {
          if (location.origin !== url) return;
          Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
          sessionStorage.setItem("chausar.window-workspace." + location.host, ws);
          localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [ws] }));
        },
        { url: app.url, token: app.token, ws, language },
      );
      await page.goto(app.url + "/agents/" + agent.id + "?tab=details");
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      await button(hi ? "खाते जाँचें" : "Review accounts").click();
      const select = page.getByRole("checkbox", {
        name: hi ? /को नई चैट भेजने की अनुमति दें/ : /to receive new chats/,
      });
      await expect(select).toHaveCount(2);
      const approve = button(hi ? "चुने हुए खाते इस्तेमाल करें" : "Use selected accounts");
      await select.last().click();
      await expect(approve).toBeDisabled();
      await select.first().click();
      await approve.click();
      const disable = button(hi ? "नई चैट के लिए बंद करें" : "Turn off for new chats");
      await expect(disable).toBeVisible();
      await page.reload();
      await expect(disable).toBeVisible();
      await disable.scrollIntoViewIfNeeded();
      await page.screenshot({ path: info.outputPath("accounts.png") });
      expect([asked("codex"), asked(second.id)]).toEqual(baseline);
      const send = async () => {
        const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as {
          id: string;
        };
        await app.call("messages.send", { conversation_id: chat.id, text: "What paper should I use?" }, ws);
      };
      await send();
      await expect.poll(() => asked(second.id)).toBe(baseline[1] + 1);
      expect(asked("codex")).toBe(baseline[0]);
      await disable.click();
      await expect(disable).toBeHidden();
      await expect(
        page.getByText(hi ? "अपने आप खाता चुनना बंद है" : "Automatic choice is off", { exact: true }),
      ).toBeVisible();
      await send();
      await expect.poll(() => asked("codex")).toBe(baseline[0] + 1);
      expect(asked(second.id)).toBe(baseline[1] + 1);
    } finally {
      app.stop();
      rmSync(home, { recursive: true, force: true });
    }
  });
}
