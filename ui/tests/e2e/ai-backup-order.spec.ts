import { createServer } from "node:http";
import type { Input, OpName, Output, RunState } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const model = "studio/shared-model";
const names = { primary: "Primary desk", first: "North desk", second: "South desk" };
type Desk = keyof typeof names;
type Outcome = "answer" | "limit" | "refuse";
const key = (desk: Desk) => `synthetic-backup-${desk}`;
const route = (desk: Desk) => `/${desk}/v1`;
const desks = ["primary", "first", "second"] as const;

async function gateway() {
  const outcomes: Record<Desk, Outcome> = { primary: "answer", first: "answer", second: "answer" };
  const calls: { desk: Desk; model: string; keyMatches: boolean }[] = [];
  const server = createServer(async (request, response) => {
    const desk = desks.find((desk) => request.url === route(desk) + "/chat/completions");
    if (request.method !== "POST" || !desk) {
      response.writeHead(404).end();
      return;
    }
    let raw = "";
    for await (const part of request) raw += part;
    const body = JSON.parse(raw);
    const keyMatches = request.headers.authorization === `Bearer ${key(desk)}`;
    calls.push({ desk, model: body.model, keyMatches });
    if (!keyMatches || body.model !== model) {
      response.writeHead(400).end();
      return;
    }
    const outcome = outcomes[desk];
    if (outcome !== "answer") {
      const limited = outcome === "limit";
      response
        .writeHead(limited ? 429 : 400, { "content-type": "application/json", "retry-after": "600" })
        .end(
          JSON.stringify({ error: { code: limited ? "rate_limit_exceeded" : "content_policy_violation" } }),
        );
      return;
    }
    const reply = {
      model,
      choices: [{ index: 0, delta: { content: `Reply from ${names[desk]}.` }, finish_reason: "stop" }],
    };
    response
      .writeHead(200, { "content-type": "text/event-stream" })
      .end(`data: ${JSON.stringify(reply)}\n\ndata: [DONE]\n\n`);
  });
  const port = await listenLocal(server, 0);
  return { address: `http://127.0.0.1:${port}`, calls, outcomes, close: () => closeLocal(server) };
}

test("the saved backup order routes identical models to the chosen accounts", async ({ page, fresh }) => {
  test.setTimeout(60_000);
  const ws = await fresh.workspace("Model routing");
  const call = <N extends OpName>(op: N, input: Input<N>) => fresh.call(op, input, ws) as Promise<Output<N>>;
  const server = await gateway();
  try {
    const add = (desk: Desk) =>
      call("providers.add", {
        name: names[desk],
        base_url: server.address + route(desk),
        key: key(desk),
        manual_model: model,
      });
    const primary = await add("primary");
    const first = await add("first");
    const second = await add("second");
    await call("providers.set_default", { id: primary.id, model });
    await fresh.open(page, "/settings/ai", ws);

    const edit = page.getByRole("button", { name: "Edit backups" });
    const editor = page.getByRole("dialog", { name: "Backup accounts" });
    const save = editor.getByRole("button", { name: "Save backups" });
    await edit.click();
    for (const name of [first.name, second.name]) {
      await editor.getByRole("combobox", { name: "AI", exact: true }).click();
      await page.getByRole("option", { name, exact: true }).click();
      await editor.getByRole("combobox", { name: "Model", exact: true }).click();
      await page.getByRole("option", { name: model, exact: true }).click();
      await editor.getByRole("button", { name: "Add backup" }).click();
      await expect(save).toBeDisabled();
      const consent = editor.getByRole("checkbox", {
        name: `Allow ${name} to receive future conversation content automatically`,
      });
      await expect(consent).not.toBeChecked();
      await consent.click();
    }
    await save.click();
    await expect(editor).toBeHidden();
    await expect(page.getByText(`${second.name} · ${model}`, { exact: true })).toBeVisible();
    await edit.click();
    const move = editor.getByRole("button", { name: `Move ${second.name} · ${model} up` });
    await move.click();
    await save.click();
    await expect(editor).toBeHidden();

    await page.reload();
    await edit.click();
    await expect(editor.getByRole("listitem")).toHaveText([
      new RegExp(`${second.name} · ${model}`),
      new RegExp(`${first.name} · ${model}`),
    ]);
    await expect(move).toBeDisabled();
    await editor.getByRole("button", { name: "Cancel" }).click();
    expect((await call("providers.choices", {})).fallback).toEqual([
      { provider_id: second.id, model, effort: null },
      { provider_id: first.id, model, effort: null },
    ]);

    const ask = async (agentName: string, state: RunState, pin = false) => {
      const agent = await call("agents.create", { name: agentName, provider_id: primary.id, model });
      if (pin) {
        await page.goto(`${fresh.url}/agents/${agent.id}?tab=details`);
        const toggle = page.getByRole("switch", { name: "Never switch accounts automatically" });
        await toggle.click();
        await expect(toggle).toBeChecked();
        await page.reload();
        await expect(toggle).toBeChecked();
      }
      const chat = await call("conversations.create", { agent_ids: [agent.id] });
      await page.goto(`${fresh.url}/chat/${chat.id}`);
      const box = page.getByRole("textbox", { name: `Message ${agentName}` });
      await box.fill("Check the sample inventory.");
      await box.press("Enter");
      const latest = async () => (await call("runs.list", { conversation_id: chat.id }))[0];
      await expect.poll(async () => (await latest())?.state).toBe(state);
      const run = await latest();
      if (!run) throw new Error(`No run for ${agentName}`);
      return { chat, run };
    };
    const expectCalls = (...order: Desk[]) => {
      expect(server.calls).toEqual(order.map((desk) => ({ desk, model, keyMatches: true })));
      server.calls.length = 0;
    };

    server.calls.length = 0; // Connection tests above used the same gateways.
    server.outcomes.primary = "limit";
    const { chat, run } = await ask("Inventory", "done");
    expectCalls("primary", "second");
    expect(run.choice).toMatchObject({ provider_id: second.id, model });
    expect(run.tried).toEqual([primary.id]);
    await expect(page.getByRole("article", { name: "Inventory said" })).toContainText(
      "Reply from South desk.",
    );
    await expect(page.getByText(/Continuing with South desk/)).toBeVisible();
    const transcript = await call("messages.list", { conversation_id: chat.id });
    const reply = transcript.find((message) =>
      message.parts.some((part) => part.type === "text" && part.text === "Reply from South desk."),
    );
    expect(reply?.provenance).toEqual({
      provider: second.id,
      model,
    });

    server.outcomes.second = "limit";
    const later = (await ask("Inventory review", "done")).run;
    expectCalls("primary", "second", "first");
    expect(later.tried).toEqual([primary.id, second.id]);
    expect(later.choice).toMatchObject({ provider_id: first.id, model });
    expect(later.result).toBe("Reply from North desk.");

    const pinned = (await ask("Pinned inventory", "waiting", true)).run;
    expectCalls("primary");
    expect(pinned.choice.provider_id).toBe(primary.id);
    expect(pinned.waiting).toEqual([
      expect.objectContaining({ kind: "provider", key: `provider:${primary.id}` }),
    ]);

    server.outcomes.primary = "refuse";
    const refused = (await ask("Private inventory", "failed")).run;
    expectCalls("primary");
    expect(refused.error?.code).toBe("denied");
    expect(refused.choice.provider_id).toBe(primary.id);
  } finally {
    await server.close();
  }
});
