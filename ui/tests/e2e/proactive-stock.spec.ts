import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { Page, TestInfo } from "@playwright/test";
import type {
  Approval,
  ConnectStep,
  DecisionRow,
  NoticesNow,
  Object as BusinessObject,
  Policy,
  Receipt,
  ThreadRow,
  ThreadView,
  WorkflowRunsPage,
  WorkflowRunView,
  WorkflowView,
} from "../../src/contracts";
import { expect, KEYS, type Stage, test } from "./fixtures";
import { listenLocal } from "./loopback";

const text = "Last carton of indigo labels opened.";

// Deliver the same message under fresh poll offsets. The ticket desk deliberately
// ignores idempotency keys, so even a repeated attempt would be visible here.
async function stockroom() {
  const newMessage = () => ({
    message_id: 71,
    text,
    date: Math.floor(Date.now() / 1000),
    chat: { id: 5001, type: "private" },
    from: { id: 5001, first_name: "Mira" },
  });
  const updates: { update_id: number; message: ReturnType<typeof newMessage> }[] = [];
  const sent: number[] = [];
  const requests: { method?: string; path?: string; key?: string; body: string; reference: string }[] = [];
  let offset = 0;
  const service = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    res.setHeader("content-type", "application/json");
    if (req.url?.endsWith("/getMe"))
      return res.end(
        JSON.stringify({
          ok: true,
          result: { id: 42, is_bot: true, first_name: "Stock", username: "indigo_stock_bot" },
        }),
      );
    if (req.url?.endsWith("/getUpdates")) {
      offset = JSON.parse(body).offset;
      const result = updates.filter((u) => u.update_id >= offset);
      sent.push(...result.map((u) => u.update_id));
      return res.end(JSON.stringify({ ok: true, result }));
    }
    const reference = randomUUID();
    requests.push({
      method: req.method,
      path: req.url,
      key: req.headersDistinct["idempotency-key"]?.[0],
      body,
      reference,
    });
    res.end(JSON.stringify({ reference }));
  });
  const port = await listenLocal(service, 0);
  return {
    service,
    requests,
    base: "http://127.0.0.1:" + port,
    review: "http://localhost:" + port + "/request-quote",
    sent,
    deliver: () =>
      updates.push({ update_id: updates.length + 1, message: updates[0]?.message ?? newMessage() }),
    offset: () => offset,
  };
}

function stockCheck(connection_id: string, stockId: string, url: string, review: string) {
  const item = "{{ nodes.stock.output.fields.name }}";
  const remaining = "{{ nodes.stock.output.fields.remaining }}";
  const minimum = "{{ nodes.stock.output.fields.minimum }}";
  return {
    title: "Check indigo label stock",
    definition: {
      nodes: [
        {
          id: "alert",
          kind: "trigger",
          config: {
            on: "message",
            channel: "telegram",
            mailbox: { connection_id, account_id: "42" },
            sender: "5001",
            contains: "indigo labels",
          },
        },
        { id: "stock", kind: "tool", config: { tool: "objects.get", input: { id: stockId } } },
        { id: "low", kind: "condition", config: { rules: [{ value: remaining, op: "lt", to: minimum }] } },
        { id: "enough", kind: "end", config: { result: "Enough stock" } },
        {
          id: "ticket",
          kind: "http",
          title: "Log the shortage",
          config: { method: "POST", url, body: { item, remaining, minimum } },
        },
        {
          id: "quote",
          kind: "http",
          title: "Request a supplier quote",
          config: {
            method: "POST",
            url: review,
            body: { item, reference: "{{ nodes.ticket.output.body.reference }}" },
          },
        },
      ],
      edges: [
        { from: "alert", to: "stock" },
        { from: "stock", to: "low" },
        { from: "low", port: "no", to: "enough" },
        { from: "low", port: "yes", to: "ticket" },
        { from: "ticket", to: "quote" },
      ],
    },
  };
}

// Capture actual browser delivery across reloads, without using system notifications.
async function listen(page: Page) {
  const notices: { title: string; body: string; tag: string }[] = [];
  await page.exposeFunction("recordNotice", (n: (typeof notices)[number]) => notices.push(n));
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ desktopNotices: true, noticePreviews: true }));
    document.hasFocus = () => false;
    Object.assign(window, {
      Notification: class {
        static permission = "granted";
        onclick?: () => void;
        constructor(title: string, { body, tag }: NotificationOptions) {
          Object.assign(window, { openNotice: () => this.onclick?.() });
          void (window as unknown as { recordNotice: (n: unknown) => Promise<number> }).recordNotice({
            title,
            body,
            tag,
          });
        }
        close() {}
      },
    });
  });
  return notices;
}

test("declining the supplier quote after redelivery and restart keeps only the shortage ticket", async ({
  fresh,
  page,
}, info) => {
  await reviewStock(fresh, page, info, "No");
});

test("approving the supplier quote after redelivery and restart sends each request once", async ({
  fresh,
  page,
}, info) => {
  await reviewStock(fresh, page, info, "Send it");
});

async function reviewStock(app: Stage, page: Page, info: TestInfo, answer: "No" | "Send it") {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Indigo Print");
  const call = (name: string, input: object = {}) => app.call(name, input, ws);
  await call("briefings.settings_save", {
    morning: false,
    morning_at: "08:00",
    evening: false,
    evening_at: "18:00",
    quiet_from: "00:00",
    quiet_to: "00:00",
  });
  await call("objects.type_save", {
    name: "stock_item",
    title: "Stock item",
    plural: "Stock items",
    title_field: "name",
    fields: [
      { key: "name", title: "Item", kind: "text" },
      { key: "remaining", title: "Cartons left", kind: "integer" },
      { key: "minimum", title: "Minimum", kind: "integer" },
    ],
  });
  const fields = { name: "Indigo labels", remaining: 1, minimum: 4 };
  const stock = (await call("objects.create", { type: "stock_item", fields })) as BusinessObject;
  const desk = await stockroom();
  try {
    await app.call("settings.set", {
      key: "workflows.http_private_hosts",
      value: ["127.0.0.1", "localhost"],
    });
    const { connection_id } = (await call("connections.start", {
      connector: "telegram",
      config: { base_url: desk.base, long_poll_seconds: 0, poll_seconds: 5, timeout_seconds: 2 },
    })) as ConnectStep;
    await call("connections.finish", { connection_id, values: { token: "123:local" } });
    const url = desk.base + "/shortages";
    const workflow = (await call(
      "workflows.save",
      stockCheck(connection_id, stock.id, url, desk.review),
    )) as WorkflowView;
    const workflow_id = workflow.id;
    await call("workflows.publish", { id: workflow_id, hash: workflow.hash });
    // Leave capacity for a duplicate. Only the ticket host is covered by this permission.
    const policy = {
      title: "Log stock shortages",
      rule: "allow",
      scope: {
        workflow_ids: [workflow_id],
        tools: ["workflows.http"],
        effects: ["send"],
        recipients: ["127.0.0.1"],
      },
      limits: { count_per_day: 2, expires_at: Date.now() + 3_600_000 },
    };
    const grant = (await call("permissions.save", { policy })) as Policy;
    const approvals = () => call("approvals.list") as Promise<Approval[]>;
    const receipts = () => call("receipts.list") as Promise<Receipt[]>;
    const notices = async () => ((await call("notices.list")) as NoticesNow).list;
    const runs = async () => ((await call("workflows.runs")) as WorkflowRunsPage).runs;
    const decisions = async () =>
      ((await call("permissions.decisions")) as DecisionRow[]).filter((d) => d.tool === "workflows.http");
    const delivered = await listen(page);
    await app.open(page, "/permissions", ws);
    await expect(page.getByText(policy.title, { exact: true })).toBeVisible();
    expect(await call("permissions.list")).toMatchObject([{ ...policy, id: grant.id, enabled: true }]);
    expect(await runs()).toEqual([]);
    expect(await notices()).toEqual([]);
    expect(await receipts()).toEqual([]);
    expect(desk.requests).toEqual([]);

    // Two deliveries in one poll, then a third after restarting the same workspace.
    desk.deliver();
    desk.deliver();
    await expect
      .poll(runs, { timeout: 15_000 })
      .toMatchObject([
        { state: "waiting", cause: { source: "message" }, waits: [{ node_id: "quote", kind: "approval" }] },
      ]);
    expect(desk.sent).toEqual([1, 2]);
    const id = (await runs())[0]!.id;
    const read = () => call("workflows.run_get", { id }) as Promise<WorkflowRunView>;
    const threads = () => call("inbox.threads") as Promise<ThreadRow[]>;
    const [thread] = await threads();
    const inbox = () => call("inbox.thread", { id: thread!.id }) as Promise<ThreadView>;
    const original = await inbox();
    expect(original).toMatchObject({
      untrusted: true,
      messages: [{ direction: "in", external_id: "5001:71", text }],
    });
    const run = await read();
    expect(run).toMatchObject({
      mode: "live",
      workflow_id,
      input: { message_id: original.messages[0]!.id, connection_id, text },
    });
    const step = (node: string) => run.steps.find((s) => s.node_id === node);
    expect(step("stock")).toMatchObject({ state: "done", output: { id: stock.id, fields } });
    expect(step("low")).toMatchObject({ state: "done", ports: ["yes"] });
    const body = { item: fields.name, remaining: fields.remaining, minimum: fields.minimum };
    expect(desk.requests).toMatchObject([{ method: "POST", path: "/shortages" }]);
    const hit = desk.requests[0]!;
    expect(hit.key).toBeTruthy();
    expect(JSON.parse(hit.body)).toEqual(body);
    const reference = hit.reference;
    const saved = await receipts();
    expect(saved).toMatchObject([
      {
        run_id: id,
        step: "ticket",
        key: "http:" + hit.key,
        tool: "workflows.http",
        state: "confirmed",
        attempts: 1,
        request: { method: "POST", url, body },
        response: { status: 200, body: { reference } },
      },
    ]);
    expect(run.receipts).toEqual(saved);
    const audit = await decisions();
    expect(audit).toMatchObject([
      { rule: "ask", effect: "send" },
      { rule: "allow", effect: "send", policy_id: grant.id },
    ]);
    const pending = await approvals();
    expect(pending).toMatchObject([
      {
        state: "pending",
        tool: "workflows.http",
        facts: { recipient: "localhost" },
        input: { method: "POST", url: desk.review, body: { item: fields.name, reference } },
      },
    ]);
    const request = pending[0]!;
    expect(run.waits[0]!.key).toBe("approval:" + request.id);
    const open = await notices();
    expect(open).toMatchObject([
      { kind: "needs_you", path: "/approvals/" + request.id, things: [request.id], body: request.summary },
    ]);
    expect(open[0]!.body).toContain(reference);
    expect(open[0]!.body).toContain(fields.name);
    await expect
      .poll(() => delivered)
      .toEqual([{ title: open[0]!.title, body: request.summary, tag: ws + ":" + open[0]!.key }]);
    await page.evaluate(() => (window as unknown as { openNotice: () => void }).openNotice());
    await expect(page).toHaveURL(app.url + "/approvals?panel=approval:" + request.id);
    const panel = page.getByRole("complementary", { name: "Details" });
    await expect(panel).toContainText(reference);
    await expect(panel).toContainText(desk.review);
    if (answer === "No") await page.screenshot({ path: info.outputPath("supplier-review.png") });

    await page.goto("about:blank");
    await app.kill();
    desk.deliver();
    await app.restart();
    await app.open(page, "/approvals", ws);
    await expect(page.getByRole("article", { name: request.summary })).toBeVisible();
    // Polling with offset 4 proves the inbox committed the third delivery.
    await expect.poll(desk.offset, { timeout: 20_000 }).toBe(4);
    expect(desk.sent).toEqual([1, 2, 3]);
    expect(await threads()).toMatchObject([{ id: thread!.id, connection_id }]);
    expect((await inbox()).messages).toEqual(original.messages);
    expect(await runs()).toMatchObject([{ id, state: "waiting" }]);
    expect(await approvals()).toEqual(pending);
    expect(await notices()).toEqual(open);
    expect(await receipts()).toEqual(saved);
    expect(desk.requests).toEqual([hit]);
    expect(delivered).toHaveLength(1);
    await page.getByRole("button", { name: answer, exact: true }).click();
    if (answer === "No") {
      await expect.poll(approvals).toMatchObject([{ id: request.id, state: "declined" }]);
      await expect
        .poll(runs)
        .toMatchObject([{ id, state: "failed", error: { node_id: "quote", code: "denied" } }]);
      await expect(page.getByText("You said no", { exact: true })).toBeVisible();
      expect(await receipts()).toEqual(saved);
      expect((await read()).receipts).toEqual(saved);
      expect(desk.requests).toEqual([hit]);
    } else {
      await expect.poll(approvals).toMatchObject([{ id: request.id, state: "done" }]);
      await expect.poll(runs).toMatchObject([{ id, state: "done", waits: [] }]);
      await expect(page.getByText("Sent", { exact: true })).toBeVisible();
      await page.screenshot({ path: info.outputPath("supplier-approved.png") });
      expect(desk.requests).toMatchObject([hit, { method: "POST", path: "/request-quote" }]);
      const quote = desk.requests[1]!;
      expect(quote.key).toBeTruthy();
      expect(quote.key).not.toBe(hit.key);
      expect(JSON.parse(quote.body)).toEqual({ item: fields.name, reference });
      const confirmed = await receipts();
      expect(confirmed).toMatchObject([
        {
          run_id: id,
          step: "quote",
          key: "http:" + quote.key,
          tool: "workflows.http",
          state: "confirmed",
          attempts: 1,
          request: { method: "POST", url: desk.review, body: { item: fields.name, reference } },
          response: { status: 200, body: { reference: quote.reference } },
        },
        saved[0],
      ]);
      const done = await read();
      expect(done.receipts).toEqual([saved[0], confirmed[0]]);
      expect(done.steps.find((s) => s.node_id === "ticket")).toEqual(step("ticket"));
      expect(done.steps.find((s) => s.node_id === "quote")).toMatchObject({
        id: run.waits[0]!.step_id,
        state: "done",
        output: { body: { reference: quote.reference } },
      });
    }
    expect(await call("workflows.list")).toMatchObject({ workflows: [{ id: workflow_id }] });
    expect(await decisions()).toEqual(audit);
    expect(await notices()).toEqual([]);
    expect(await call("permissions.list")).toEqual([grant]);
    expect(delivered).toHaveLength(1);
  } finally {
    desk.service.close();
    desk.service.closeAllConnections();
  }
}
