import { expect, test } from "@playwright/test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Input, OpName, Output, Provider } from "../../src/contracts";
import { startEngine, type World } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const program = new URL("../fixtures/follow-up-program.cjs", import.meta.url);

async function connect(app: World, ws: string, name: string, command: string) {
  const builtIn = name === "claude" || name === "codex";
  const op = builtIn ? "providers.connect" : "providers.add";
  const input = builtIn ? { id: name } : { name: "Sample ACP", command };
  const reply = await fetch(app.url + "/api/op/" + op, {
    method: "POST",
    headers: {
      authorization: "Bearer " + app.token,
      "content-type": "application/json",
      "x-chausar-workspace": ws,
    },
    body: JSON.stringify(input),
  });
  const { ok, error } = (await reply.json()) as {
    ok?: Provider;
    error?: { data?: { before_connect?: string } };
  };
  if (ok) return ok;
  expect(error).toMatchObject({ code: "not_allowed_now", data: { need: "agreement" } });
  return (await app.call(
    op,
    { ...input, agreed: true, reviewed_access: error!.data!.before_connect },
    ws,
  )) as Provider;
}

test.use({ trace: "off" });

for (const name of ["claude", "codex", "pi-acp", "sample-acp"]) {
  test(`a local suggestion after a ${name} reply needs no second prompt`, async ({ page }) => {
    test.skip(process.platform === "win32", "Uses executable Unix fixtures");
    const bare = mkdtempSync(join(tmpdir(), "chausar-local-follow-up-"));
    let engine: World | undefined;
    try {
      const executable = join(bare, name);
      writeFileSync(executable, `#!${process.execPath}\n${readFileSync(program, "utf8")}`, { mode: 0o700 });
      const app = await startEngine(0, {
        ui,
        env: { HOME: bare, PATH: bare + ":/usr/bin:/bin", SHELL: "/bin/sh", CHAUSAR_KEY: "file" },
      });
      engine = app;
      const { id: ws } = (await app.call("workspaces.create", {
        kind: "business",
        name: "Boxes",
      })) as Output<"workspaces.create">;
      const call = <N extends OpName>(op: N, input: Input<N>) =>
        app.call(op, input, ws) as Promise<Output<N>>;
      const provider = await connect(app, ws, name, executable);
      expect(provider, provider.reason ?? undefined).toMatchObject({ connected: true, state: "ready" });
      await call("providers.allow_work", {
        id: provider.id,
        allowed: true,
        reviewed: provider.work_revision,
      });
      const agent = await call("agents.create", {
        name: "Mira",
        autonomy: "suggest",
        provider_id: provider.id,
        wait_for_ai: true,
      });
      const chat = await call("conversations.create", { agent_ids: [agent.id] });
      const where = { conversation_id: chat.id };
      await call("conversations.set_suggestions", { ...where, enabled: true, local_only: true });
      const privateLog = join(app.home, "programs", provider.id, "home", "requests");
      const log = existsSync(privateLog) ? privateLog : join(bare, "requests");
      writeFileSync(log, "");
      const sent = await call("messages.send", { ...where, text: "Compare the boxes." });
      const messages = () => call("messages.list", where);
      const suggestion = "What does ₹340 include?";
      // Inspect the completed offer before opening any client.
      await expect
        .poll(
          async () => {
            const reply = (await messages()).find((m) => m.sender.kind === "agent" && m.state === "complete");
            if (!reply) return;
            return call("conversations.suggestion", {
              ...where,
              question_id: sent.message_id,
              reply_id: reply.id,
            });
          },
          { timeout: 15000 },
        )
        .toEqual({ enabled: true, local_only: true, text: suggestion });
      await page.addInitScript(
        ({ url, token, ws }) => {
          if (location.origin !== url) return;
          Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
          sessionStorage.setItem("chausar.window-workspace." + location.host, ws);
        },
        { url: app.url, token: app.token, ws },
      );
      await page.goto(app.url + "/chat/" + chat.id);
      const box = page.locator("textarea[data-message]").first();
      const offer = page.getByRole("button", { name: /What does ₹340 include/ });
      await expect(offer).toBeVisible();
      const dismiss = name === "pi-acp" || name === "codex";
      await box.press(dismiss ? "Escape" : "Tab");
      await expect(offer).toHaveCount(0);
      await expect(box).toHaveValue(dismiss ? "" : suggestion);
      expect(await messages()).toHaveLength(2);
      expect(readFileSync(log, "utf8")).toBe("x");
    } finally {
      engine?.stop();
      rmSync(bare, { recursive: true, force: true });
    }
  });
}
