import type { Conversation, Pairing, QueuedMessage } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

test("Stop preserves older instructions but lets a new correction run first", async ({ app, page }) => {
  const ws = await app.workspace("Team desk");
  const { id } = (await app.call(
    "conversations.create",
    { title: "Correcting a brief" },
    ws,
  )) as Conversation;
  const input = { conversation_id: id };
  await app.open(page, "/chat/" + id, ws);
  await app.call("messages.send", { ...input, text: "Make a long list of supplies" }, ws);
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 1 of the list",
  );
  for (const text of ["Check the first brief", "Check the second brief"])
    await app.call("messages.send", { ...input, text, mode: "queue" }, ws);
  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(queue.getByText("Check the second brief")).toBeVisible();
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(queue.getByText("Held after Stop")).toHaveCount(2);
  await page.reload();
  await expect(queue.getByText("Held after Stop")).toHaveCount(2);
  await expect(page.getByRole("button", { name: "Draft a continuation" })).toBeVisible();
  await queue.getByRole("button", { name: "Change" }).first().click();
  await queue.getByRole("textbox").fill("Revised brief");
  await queue.getByRole("button", { name: "Save" }).click();
  await expect(queue.getByText("Revised brief")).toBeVisible();
  const inputBox = page.getByRole("textbox", { name: /Message/ }).last();
  await inputBox.fill("Ignore those instructions. Review this first.");
  await inputBox.press("Enter");
  const mine = page.getByRole("article", { name: "You said" });
  await expect(mine).toHaveCount(2);
  await expect(mine.last()).toContainText("Review this first.");
  await expect
    .poll(async () => ((await app.call("conversations.get", { id }, ws)) as Conversation).active)
    .toHaveLength(0);
  const rows = async () => (await app.call("messages.queue", input, ws)) as QueuedMessage[];
  expect((await rows()).map((m) => m.state)).toEqual(["after_stop", "after_stop"]);
  await queue.getByRole("button", { name: "Send again" }).last().click();
  await expect(mine).toHaveCount(3);
  await expect(mine.last()).toContainText("Check the second brief");
  await expect(queue.getByText("Held after Stop")).toHaveCount(1);
  await queue.getByRole("button", { name: "Take it back" }).click();
  await expect(queue).toHaveCount(0);
  expect(await rows()).toEqual([]);
});

async function join(app: Stage, name: string, ws: string) {
  const { code } = (await app.call("devices.pair_start", {
    name,
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await result.json()) as { ok: { device_id: string; token: string } };
  return { id: ok.device_id, call: caller(app.url, ok.token) };
}

test("the queue skips users who can no longer send to this workspace and protects other authors", async ({
  app,
}) => {
  const ws = await app.workspace("Old room");
  const other = await app.workspace("Other room");
  const { id } = (await app.call(
    "conversations.create",
    { title: "Delivery permissions" },
    ws,
  )) as Conversation;
  const input = { conversation_id: id };
  await app.call("conversations.pause", { id }, ws);
  const [removed, limited, reader, writer] = await Promise.all(
    ["First", "Second", "Third", "Fourth"].map((n) => join(app, n, ws)),
  );
  for (const [p, text] of [
    [removed!, "old phone"],
    [limited!, "old team"],
    [reader!, "read only"],
    [writer!, "active member"],
  ] as const)
    await p.call("messages.send", { ...input, text }, ws);
  const rows = async () => (await app.call("messages.queue", input, ws)) as QueuedMessage[];
  const initial = await rows();
  await removed!.call("messages.queue_hold", { id: initial[0]!.id }, ws);
  await expect(
    writer!.call("messages.queue_reorder", { ...input, ids: initial.map((x) => x.id).reverse() }, ws),
  ).rejects.toThrow();
  await app.call("devices.revoke", { id: removed!.id });
  await app.call("devices.set_workspaces", { id: limited!.id, workspaces: [other] });
  await app.call("devices.set_role", { id: reader!.id, role: "viewer" });
  await app.call("conversations.resume", { id }, ws);
  await expect.poll(rows).toHaveLength(0);
  const messages = (await app.call("messages.list", input, ws)) as {
    sender: { kind: string; device_id?: string };
  }[];
  expect(messages.filter((m) => m.sender.kind === "person").map((m) => m.sender.device_id)).toEqual([
    writer!.id,
  ]);
});

test("a slow Stop cannot cancel a teammate's newer reply, and a fresh Stop still works", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Delayed desk");
  const { id } = (await app.call("conversations.create", { title: "Two replies" }, ws)) as Conversation;
  let delayed: (() => void) | undefined;
  let expected: string[] | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { op?: string; input?: { expected_run_ids?: string[] } };
      if (frame.op === "runs.stop" && !delayed) {
        expected = frame.input?.expected_run_ids;
        delayed = () => server.send(message);
      } else server.send(message);
    });
  });
  await app.open(page, "/chat/" + id, ws);
  const ask = async (text: string) =>
    (await app.call("messages.send", { conversation_id: id, text }, ws)) as { run_id: string };
  const first = await ask("Make a long list of supplies");
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 1 of the list",
  );
  const stop = page.getByRole("button", { name: "Stop", exact: true });
  await stop.click();
  await expect.poll(() => expected).toEqual([first.run_id]);
  await expect(stop).toBeDisabled();
  await app.call("runs.stop", { id: first.run_id }, ws);
  const second = await ask("Make a long list of improvements");
  await expect(page.getByRole("article", { name: "You said" }).last()).toContainText("improvements");
  await expect(stop).toBeEnabled();
  delayed!();
  const warning = page.getByRole("alert").filter({ hasText: "The work in this chat changed" });
  await expect(warning).toBeVisible();
  const active = async () =>
    ((await app.call("conversations.get", { id }, ws)) as Conversation).active.map((r) => r.id);
  expect(await active()).toEqual([second.run_id]);
  await stop.click();
  await expect.poll(active).toEqual([]);
  await expect(warning).toHaveCount(0);
  expect(((await app.call("runs.get", { id: second.run_id }, ws)) as { state: string }).state).toBe(
    "stopped",
  );
});
