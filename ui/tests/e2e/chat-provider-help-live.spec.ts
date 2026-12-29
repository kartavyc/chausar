import { expect, test } from "@playwright/test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Input, OpName, Output, Provider } from "../../src/contracts";
import { startEngine, type World } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const program = new URL("../fixtures/provider-helpers.cjs", import.meta.url);

async function connect(engine: World, ws: string, executable: string, claude: boolean) {
  const op = claude ? "providers.connect" : "providers.add";
  const input = claude ? { id: "claude" } : { name: "Sample ACP", command: executable };
  const response = await fetch(engine.url + "/api/op/" + op, {
    method: "POST",
    headers: {
      authorization: "Bearer " + engine.token,
      "content-type": "application/json",
      "x-chausar-workspace": ws,
    },
    body: JSON.stringify(input),
  });
  const { ok, error } = (await response.json()) as {
    ok?: Provider;
    error?: { data?: { before_connect?: string } };
  };
  if (ok) return ok;
  expect(error).toMatchObject({ code: "not_allowed_now", data: { need: "agreement" } });
  return (await engine.call(
    op,
    { ...input, agreed: true, reviewed_access: error!.data!.before_connect },
    ws,
  )) as Provider;
}

for (const [programName, label] of [
  ["claude", "Claude"],
  ["pi-acp", "Pi"],
  ["sample-acp", "ACP"],
] as const) {
  for (const hi of [false, true])
    test(`${label} helpers stream separate actions and outcomes before the reply ends (${hi ? "390 Hindi" : "desktop English"})`, async ({
      page,
    }) => {
      test.skip(process.platform === "win32", "Uses executable Unix fixtures");
      test.setTimeout(60_000);
      const bare = mkdtempSync(join(tmpdir(), "chausar-helpers-"));
      const advance = (stage: string) => writeFileSync(join(bare, stage), "");
      let app: World | undefined;
      try {
        const executable = join(bare, programName);
        writeFileSync(executable, `#!${process.execPath}\n${readFileSync(program, "utf8")}`, { mode: 0o700 });
        const engine = (app = await startEngine(0, {
          ui,
          env: { HOME: bare, PATH: bare + ":/usr/bin:/bin", SHELL: "/bin/sh", CHAUSAR_KEY: "file" },
        }));
        const call = <N extends OpName>(name: N, input: Input<N>, ws?: string) =>
          engine.call(name, input, ws) as Promise<Output<N>>;
        const { id: ws } = await call("workspaces.create", { kind: "business", name: "Orchid samples" });
        const claude = programName === "claude";
        const provider = await connect(engine, ws, executable, claude);
        expect(provider).toMatchObject({ connected: true, state: "ready" });
        await call(
          "providers.allow_work",
          { id: provider.id, allowed: true, reviewed: provider.work_revision },
          ws,
        );
        const lead = (await call("agents.list", {}, ws)).find((a) => a.lead)!;
        await call("agents.update", { id: lead.id, autonomy: "suggest", provider_id: provider.id }, ws);
        const chat = await call("conversations.create", { agent_ids: [lead.id] }, ws);
        const language = hi ? "hi" : "en";
        await page.setViewportSize(hi ? { width: 390, height: 844 } : { width: 1440, height: 900 });
        await page.addInitScript(
          ({ host, ws, language }) => {
            localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
            sessionStorage.setItem("chausar.window-workspace." + host, ws);
            localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
          },
          { host: new URL(engine.url).host, ws, language },
        );

        // Delay only detail reads. The actual engine still sends signals, and
        // a late snapshot must not roll the pane back to an earlier count.
        let slow = false;
        let leaked = false;
        const held: (() => void)[] = [];
        await page.routeWebSocket("**/rpc", (socket) => {
          const server = socket.connectToServer();
          const details = new Set<number>();
          socket.onMessage((data) => {
            const { id, op } = JSON.parse(String(data));
            if (op === "messages.get") details.add(id);
            server.send(data);
          });
          server.onMessage((data) => {
            leaked ||= String(data).includes("orchid-private-");
            if (details.delete(JSON.parse(String(data)).id) && slow) held.push(() => socket.send(data));
            else socket.send(data);
          });
        });
        await page.goto(engine.url + "/chat/" + chat.id + "#token=" + engine.token);
        await page.locator("textarea[data-message]").first().fill("Review the orchid samples");
        await page.getByRole("button", { name: hi ? "भेजें" : "Send", exact: true }).click();
        const list = page
          .getByRole("main")
          .getByRole("list", { name: hi ? "प्रदाता के सहायक" : "Provider helpers" });
        const allow = page.getByRole("button", { name: hi ? "एक बार अनुमति दें" : "Allow once", exact: true });
        const name = label + (hi ? " का सहायक · खोजबीन" : " helper · Research");
        const first = name + " (1)";
        const second = name + " (2)";
        const row = (name: string) => list.getByRole("button", { name });
        const working = hi ? "चल रहा है" : "Working";
        const failed = hi ? "विफलता की सूचना मिली" : "Reported a failure";
        const done = hi ? "पूरा होने की सूचना मिली" : "Reported finished";
        const one = hi ? "साधन का 1 बार उपयोग" : "1 tool call";
        const two = hi ? "साधन का 2 बार उपयोग" : "2 tool calls";
        const search = hi ? "फ़ाइलें खोजना" : "Search files";
        const read = hi ? "फ़ाइल पढ़ना" : "Read a file";
        const command = hi ? "कमांड चलाना" : "Run a command";
        const pane = (name: string) => page.getByRole("tabpanel", { name, exact: true });
        const actions = (name: string) =>
          pane(name)
            .getByRole("list", { name: hi ? "हाल के काम" : "Recent actions" })
            .getByRole("listitem");
        const back = (name: string) =>
          pane(name)
            .getByRole("button", { name: hi ? "जवाब पर लौटें" : "Back to the reply" })
            .press("Enter");
        if (!claude) {
          await expect(allow).toBeVisible();
          await expect(list).toHaveCount(0);
          await allow.click();
          await expect(row(name)).toContainText(working);
          await allow.click();
        }
        await expect(list.getByRole("button")).toHaveCount(1);
        await row(name).press("Enter");
        await expect(pane(name)).toContainText(
          hi ? "कार्रवाई का ब्यौरा नहीं मिला।" : "No action details reported.",
        );
        slow = true;
        advance("pair");
        await expect(pane(first).getByRole("status")).toContainText(working);
        advance("actions");
        await expect(pane(first)).toContainText(one);
        await expect(actions(first)).toHaveText([search]);
        if (!hi) await expect.poll(() => held.length).toBeGreaterThan(0);
        advance("more");
        await expect(pane(first)).toContainText(two);
        await expect(actions(first)).toHaveText([search, read]);
        slow = false;
        for (const release of held) release();
        await expect(pane(first).getByRole("status")).toContainText(two);
        if (hi) await back(first);
        else {
          await page.getByRole("button", { name: "Side tab options", exact: true }).click();
          await page.getByRole("menuitem", { name: "Hide side panel" }).click();
        }
        await expect(pane(first)).toHaveCount(0);
        await expect(list.getByRole("button")).toHaveCount(2);
        await expect(row(second)).toContainText(command);
        await expect(row(second)).toContainText(one);
        advance("failure");
        await expect(row(first)).toContainText(failed);
        await expect(row(second)).toContainText(working);
        await expect(row(first).locator('[aria-live="polite"][aria-atomic="true"]')).toContainText(first);
        if (hi) await row(first).press("Space");
        else await page.getByRole("button", { name: "Show side panel" }).press("Enter");
        await expect(pane(first)).toContainText(failed);
        await expect(pane(first)).toContainText(two);
        await expect(actions(first)).toHaveText([search, read]);
        await back(first);
        await row(second).press("Enter");
        await expect(actions(second)).toHaveText([command]);
        advance("success");
        await expect(pane(second).getByRole("status")).toContainText(done);
        const reply = async () =>
          (await call("messages.list", { conversation_id: chat.id }, ws)).find((m) =>
            m.parts.some((p) => p.type === "tool" && p.name === "provider_helper"),
          );
        const live = (await reply())!;
        expect(live.state).toBe("writing");
        expect(JSON.stringify(live)).not.toContain("orchid-private-");
        expect((await call("runs.get", { id: live.run_id! }, ws)).state).toBe("working");
        advance("finish");
        await expect.poll(async () => (await reply())?.state).toBe("complete");
        await expect.poll(async () => (await call("runs.get", { id: live.run_id! }, ws)).state).toBe("done");
        await engine.kill();
        await engine.restart();
        await page.reload();
        await expect(pane(second).getByRole("status")).toContainText(done);
        await expect(actions(second)).toHaveText([command]);
        await back(second);
        await expect(list.getByRole("button")).toHaveCount(2);
        await expect(row(second)).toContainText(one);
        await expect(row(first)).toContainText(failed);
        await expect(row(first)).toContainText(two);
        await row(first).press("Enter");
        await expect(actions(first)).toHaveText([search, read]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
          page.viewportSize()!.width,
        );
        expect(leaked).toBe(false);
        expect(page.url()).not.toContain("orchid-private-");
        await expect(page.locator("body")).not.toContainText("orchid-private-");
      } finally {
        app?.stop();
        rmSync(bare, { recursive: true, force: true });
      }
    });
}
