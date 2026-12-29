import { createServer } from "node:http";
import type { Ops, WorkflowDefinition } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

function proposal(base: string): WorkflowDefinition {
  return {
    nodes: [
      {
        id: "start",
        kind: "trigger",
        title: "Daily orders",
        config: { on: "schedule", schedule: { every: "24h" }, skip_if_running: true },
      },
      { id: "outer", kind: "each", title: "Regions", config: { items: ["North", "South"] } },
      { id: "inner", kind: "each", title: "Orders", config: { items: ["A", "B"] } },
      {
        id: "pick",
        kind: "condition",
        title: "Needs review",
        config: { expression: "loops.outer.index == 0 and index == 1" },
      },
      {
        id: "write",
        kind: "http",
        title: "File order",
        config: {
          method: "PUT",
          url: base + "/orders",
          body: { region: "{{ loops.outer.item }}", order: "{{ item }}" },
        },
      },
      {
        id: "shape",
        kind: "transform",
        title: "Prepare review",
        config: { value: "{{ nodes.write.output.body.record }}" },
      },
      {
        id: "notify",
        kind: "http",
        title: "Notify reviewer",
        config: { method: "POST", url: base + "/notify", body: { text: "{{ nodes.shape.output }}" } },
      },
      { id: "keep", kind: "transform", config: { value: "{{ loops.outer.item }} {{ item }}" } },
      { id: "batch", kind: "transform", config: { value: "{{ nodes.inner.output.results }}" } },
      { id: "end", kind: "end", config: { result: "{{ nodes.outer.output.results }}" } },
    ],
    edges: [
      { from: "start", to: "outer" },
      { from: "outer", port: "item", to: "inner" },
      { from: "inner", port: "item", to: "pick" },
      { from: "pick", port: "yes", to: "write" },
      { from: "write", to: "shape" },
      { from: "shape", to: "notify" },
      { from: "pick", port: "no", to: "keep" },
      { from: "inner", port: "done", to: "batch" },
      { from: "outer", port: "done", to: "end" },
    ],
  };
}

test("check a lost reply after restart and retry only the failed pass of a generated workflow", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Regional orders");
  const call = <Op extends keyof Ops>(op: Op, value: Ops[Op]["input"]) =>
    app.call(op, value, ws) as Promise<Ops[Op]["output"]>;
  const run = (id: string) => call("workflows.run_get", { id });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const restart = async (id: string) => {
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    await app.open(page, "/workflows/runs/" + id, ws);
  };
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  await app.call("settings.set", { key: "workflows.http_private_hosts", value: ["127.0.0.1"] });
  // Record every request, without deduplication. Drop the connection only after accepting the order.
  const requests: unknown[] = [];
  const service = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += String(chunk);
    requests.push({
      method: req.method,
      path: req.url,
      key: req.headers["idempotency-key"],
      body: JSON.parse(body),
    });
    if (req.url === "/orders") return res.destroy();
    res.writeHead(400).end();
  });
  const base = "http://127.0.0.1:" + (await listenLocal(service, 0));
  try {
    const prompt = `Every day check orders A and B in North and South. File North B at ${base}/orders then notify the reviewer at ${base}/notify.`;
    app.ai.turns = [
      {
        when: prompt,
        steps: [
          () => ({
            text: JSON.stringify({
              title: "Review regional orders",
              explanation: prompt,
              questions: [],
              definition: JSON.stringify(proposal(base)),
            }),
          }),
        ],
      },
    ];
    await page.setViewportSize({ width: 1550, height: 940 });
    await app.open(page, "/workflows", ws);
    await button("New workflow").click();
    await page.getByLabel("What should happen, and when?").fill(prompt);
    await button("Write it").click();
    await expect(page.getByRole("heading", { name: "Review regional orders" })).toBeVisible();
    await expect(page.getByRole("group", { name: /^File order/ })).toBeVisible();
    expect(await call("workflows.list", {})).toMatchObject({ workflows: [] });
    await button("Keep it").click();
    await button("Make it live").click();
    await expect(button("Run it")).toBeVisible();
    const id = new URL(page.url()).pathname.split("/").at(-1)!;
    const workflow = () => call("workflows.get", { id });
    await expect.poll(workflow).toMatchObject({ state: "live" });
    const original = await workflow();
    expect(original.next_at).toBeGreaterThan(Date.now());
    const { id: old } = await call("workflows.run", { id, expected_hash: original.hash });
    await page.goto(app.url + "/workflows/runs/" + old);
    await button("See what it needs").click();
    await expect(page.getByRole("complementary", { name: "Details" })).toContainText(base + "/orders");
    expect(requests).toEqual([]);
    await button("Send it").click();
    const iter = "outer:0/inner:1";
    const tag = "write@" + iter;
    await expect
      .poll(() => run(old))
      .toMatchObject({
        state: "waiting",
        waits: [{ node_id: "write", kind: "receipt" }],
        receipts: [{ run_id: old, step: tag, state: "uncertain", attempts: 1 }],
      });
    const waiting = await run(old);
    const write = waiting.steps.find((s) => s.tag === tag)!;
    const receipt = waiting.receipts[0]!;
    const once = [
      { method: "PUT", path: "/orders", key: `wf:${old}:${tag}`, body: { region: "North", order: "B" } },
    ];
    expect(requests).toEqual(once);
    await restart(old);
    expect((await run(old)).steps.find((s) => s.tag === tag)).toEqual(write);
    expect((await workflow()).next_at).toBe(original.next_at);
    await button("See what it needs").click();
    await expect(button("Send it")).toHaveCount(0);
    await button("Check what happened").click();
    await expect(page.getByText("Did this happen?", { exact: true })).toBeVisible();
    await expect(page.getByText("What was sent", { exact: true })).toBeVisible();
    expect(requests).toEqual(once);
    await button("Yes, it happened").click();
    await expect
      .poll(() => run(old))
      .toMatchObject({
        state: "failed",
        error: { node_id: "shape", iter },
        receipts: [{ id: receipt.id, step: tag, state: "confirmed", attempts: 1 }],
      });
    expect((await run(old)).steps.find((s) => s.tag === tag)).toMatchObject({
      id: write.id,
      state: "done",
      output: null,
    });
    const definition = original.definition;
    definition.nodes!.find((n) => n.id === "shape")!.config = {
      value: "Review {{ loops.outer.item }} {{ item }}",
    };
    const saved = await call("workflows.save", { id, revision: original.revision, definition });
    await call("workflows.publish", { id, version: saved.version, hash: saved.hash });
    const published = await workflow();
    expect(published.next_at).toBe(original.next_at);
    await restart(old);
    const offer = "Retry with published settings";
    await button(offer).click();
    const dialog = page.getByRole("dialog", { name: offer });
    const pass = "(pass 1 of Regions and pass 2 of Orders)";
    await expect(dialog.getByText("Failed step · Prepare review " + pass, { exact: true })).toBeVisible();
    await expect(dialog.getByRole("listitem").filter({ hasText: "File order " + pass })).toHaveCount(1);
    await dialog.getByRole("button", { name: "Start new attempt", exact: true }).click();
    await expect(page.getByRole("link", { name: "Open the original run", exact: true })).toHaveAttribute(
      "href",
      "/workflows/runs/" + old,
    );
    const next = new URL(page.url()).pathname.split("/").at(-1)!;
    expect(next).not.toBe(old);
    await expect
      .poll(() => run(next))
      .toMatchObject({
        state: "waiting",
        options: { retry_of: old },
        waits: [{ node_id: "notify", kind: "approval" }],
        receipts: [],
      });
    const pending = await run(next);
    expect(pending.steps.find((s) => s.tag === tag)).toMatchObject({
      pinned: true,
      state: "done",
      output: null,
    });
    expect(pending.steps.find((s) => s.tag === "notify@" + iter)?.input).toMatchObject({
      body: { text: "Review North B" },
    });
    await restart(next);
    expect((await run(next)).waits).toEqual(pending.waits);
    await button("See what it needs").click();
    await expect(page.getByRole("complementary", { name: "Details" })).toContainText(base + "/notify");
    await expect(button("Send it")).toBeVisible();
    await call("workflows.run_cancel", { id: next });
    await expect(button("Send it")).toHaveCount(0);
    expect((await call("workflows.runs", { workflow_id: id })).runs.map((r) => r.id).sort()).toEqual(
      [old, next].sort(),
    );
    expect((await workflow()).next_at).toBe(published.next_at);
    expect(await call("receipts.list", {})).toMatchObject([
      { id: receipt.id, state: "confirmed", attempts: 1 },
    ]);
    expect(requests).toEqual(once);
  } finally {
    await closeLocal(service);
  }
});

test("a failed run still leads to the lost order receipt before any retry", async ({ fresh: app, page }) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Order checks");
  const call = <Op extends keyof Ops>(op: Op, value: Ops[Op]["input"]) =>
    app.call(op, value, ws) as Promise<Ops[Op]["output"]>;
  await app.call("settings.set", { key: "workflows.http_private_hosts", value: ["127.0.0.1"] });
  const paths: string[] = [];
  const service = createServer(async (req, res) => {
    for await (const chunk of req) void chunk;
    paths.push(req.url!);
    if (req.url === "/orders") return res.destroy();
    res.writeHead(400).end();
  });
  const base = "http://127.0.0.1:" + (await listenLocal(service, 0));
  try {
    const definition = proposal(base);
    definition.nodes!.push({
      id: "check",
      title: "Request a check",
      kind: "http",
      config: { method: "POST", url: base + "/check", body: { region: "South" } },
    });
    definition.edges!.push({ from: "start", to: "check" });
    const title = "Review orders and checks";
    const saved = await call("workflows.save", { title, definition });
    await call("workflows.publish", { id: saved.id, hash: saved.hash });
    const { id } = await call("workflows.run", { id: saved.id });
    const run = () => call("workflows.run_get", { id });
    await expect.poll(async () => (await run()).waits.filter((w) => w.kind === "approval")).toHaveLength(2);
    const approve = async (node: string) => {
      const wait = (await run()).waits.find((w) => w.kind === "approval" && w.node_id === node)!;
      const request = await call("approvals.get", { id: wait.key.slice("approval:".length) });
      await call("approvals.answer", { id: request.id, approve: true, seen: request.facts.bound });
    };
    await approve("write");
    await expect.poll(async () => (await run()).waits.some((w) => w.kind === "receipt")).toBe(true);
    await approve("check");
    await expect.poll(run).toMatchObject({ state: "failed", error: { node_id: "check" } });
    const lost = (await run()).receipts.find((r) => r.state === "uncertain")!;
    expect(lost.step).toBe("write@outer:0/inner:1");
    await app.kill();
    await app.restart();
    await app.open(page, "/workflows", ws);
    await page.getByRole("button", { name: "Look around first", exact: true }).click();
    await expect(page).toHaveURL(app.url + "/workflows");
    const list = page.getByRole("list", { name: "Waiting for you" });
    await list.getByRole("link", { name: title }).click();
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await expect(
      page.getByText("Check this action before continuing the run.", { exact: false }),
    ).toBeVisible();
    await expect(button("Go on from there")).toHaveCount(0);
    await expect(button("Retry with published settings")).toHaveCount(0);
    await button("Check what happened").click();
    await expect(page.getByText("Did this happen?", { exact: true })).toBeVisible();
    await button("No, it did not").click();
    await expect.poll(run).toMatchObject({ state: "failed", waits: [] });
    expect((await run()).receipts.find((r) => r.id === lost.id)).toMatchObject({
      state: "not_done",
      attempts: 1,
    });
    expect(paths).toEqual(["/orders", "/check"]);
    await page.keyboard.press("Escape");
    await button("Go on from there").click();
    await expect.poll(async () => (await run()).waits.filter((w) => w.kind === "approval")).toHaveLength(2);
    expect(paths).toEqual(["/orders", "/check"]);
    await call("workflows.run_cancel", { id });
  } finally {
    await closeLocal(service);
  }
});
