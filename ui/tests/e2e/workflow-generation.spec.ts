import { createServer } from "node:http";
import type {
  Connection,
  ConnectStep,
  WorkflowRunsPage,
  WorkflowRunView,
  WorkflowView,
} from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

// Only the local provider supplies the definition. The desktop must request it, show it for
// review, save the owner's edit and start the published version through the usual controls.
function draft(url: string) {
  const count = "{{ nodes.count.output.values.field_2 }}";
  return JSON.stringify({
    title: "Daily release review",
    explanation:
      "Each day you enter the bug count. Above the limit, log the count and check open issues in parallel.",
    questions: [],
    definition: JSON.stringify({
      nodes: [
        {
          id: "start",
          title: "Every day",
          kind: "trigger",
          config: { on: "schedule", schedule: { every: "24h" } },
        },
        {
          id: "count",
          title: "Count bugs",
          kind: "human",
          config: {
            question: "How many bugs did testing find?",
            fields: [{ id: "field_2", label: "Issue count", kind: "integer", required: true }],
            choices: [{ id: "check", label: "Review count" }],
          },
        },
        {
          id: "limit",
          title: "Over the limit",
          kind: "condition",
          config: { rules: [{ value: count, op: "gt", to: 10 }] },
        },
        { id: "small", title: "Below the limit", kind: "end", config: { result: "No review needed" } },
        {
          id: "log",
          title: "Log bug count",
          kind: "http",
          config: { method: "PUT", url, body: { bugs: count } },
        },
        {
          id: "issues",
          title: "Read open issues",
          kind: "tool",
          config: { tool: "github.issues", input: { repo: "orchid/press", state: "open" } },
        },
        {
          id: "report",
          title: "Release summary",
          kind: "end",
          config: {
            result: {
              record: "{{ nodes.log.output.body.record }}",
              issue: "{{ nodes.issues.output.issues[0].title }}",
            },
          },
        },
      ],
      edges: [
        { from: "start", to: "count" },
        { from: "count", port: "check", to: "limit" },
        { from: "limit", port: "no", to: "small" },
        { from: "limit", port: "yes", to: "log" },
        { from: "limit", port: "yes", to: "issues" },
        { from: "log", to: "report" },
        { from: "issues", to: "report" },
      ],
    }),
  });
}

// Count every request, even if the same idempotency key is sent again.
async function releaseDesk() {
  const writes: unknown[] = [];
  const reads: string[] = [];
  const service = createServer(async (req, res) => {
    res.setHeader("Content-Type", "application/json");
    if (req.method === "PUT" && req.url === "/counts") {
      let body = "";
      for await (const chunk of req) body += String(chunk);
      writes.push(JSON.parse(body));
      return res.end(JSON.stringify({ record: "review-" + writes.length }));
    }
    if (req.method === "GET" && req.url === "/user")
      return res.end(JSON.stringify({ id: 42, login: "orchid-review", name: "Orchid Review" }));
    if (req.method === "GET" && req.url?.startsWith("/repos/orchid/press/issues?")) {
      reads.push(req.url);
      if (req.headers.authorization !== "Bearer local-replacement") return res.writeHead(401).end();
      return res.end(JSON.stringify([{ number: 18, title: "Fix print margins", state: "open" }]));
    }
    res.writeHead(404).end();
  });
  const base = "http://127.0.0.1:" + (await listenLocal(service, 0));
  return { service, base, writes, reads };
}

test("describe a daily workflow, edit its condition and reconnect only the waiting branch", async ({
  fresh: app,
  page,
}, info) => {
  const ws = await app.workspace("Orchid Press");
  const call = (op: string, input: object) => app.call(op, input, ws);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  await app.call("settings.set", { key: "workflows.http_private_hosts", value: ["127.0.0.1"] });
  const { service, base, writes, reads } = await releaseDesk();
  try {
    const first = (await call("connections.start", {
      connector: "github",
      method: "api_key",
      config: { base_url: base },
    })) as ConnectStep;
    await call("connections.finish", {
      connection_id: first.connection_id,
      values: { token: "local-first" },
    });
    const accounts = () => call("connections.list", { connector: "github" }) as Promise<Connection[]>;

    const url = base + "/counts";
    const prompt = `Every day ask for the bug count. Above 10, log it with PUT to ${url} and list open GitHub issues for orchid/press in parallel. Return the log reference and first issue title together.`;
    app.ai.asked = [];
    app.ai.turns = [{ when: prompt, steps: [() => ({ text: draft(url) })] }];
    await page.setViewportSize({ width: 1550, height: 940 });
    await app.open(page, "/workflows", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("New workflow").click();
    await page.getByLabel("What should happen, and when?").fill(prompt);
    await button("Write it").click();
    await expect(page.getByRole("heading", { name: "Daily release review" })).toBeVisible();
    const requests = app.ai.asked
      .map(({ input }) => JSON.stringify(input))
      .filter((text) => text.includes(prompt));
    expect(requests).toHaveLength(1);
    expect(requests[0]).toContain("Write a workflow for Chausar");
    expect(requests[0]).toContain("github.issues");
    expect(requests[0]).toContain("github: GitHub, connected");
    await expect(page.getByRole("group", { name: /^Read open issues/ })).toBeVisible();
    expect(await call("workflows.list", {})).toMatchObject({ workflows: [] });

    await button("Keep it").click();
    await expect(button("Make it live")).toBeVisible();
    await page.getByRole("group", { name: /^Count bugs/ }).click();
    const field = page.getByLabel("Name of the field", { exact: true });
    await field.fill("Bug count");
    await field.blur();
    await page.getByRole("group", { name: /^Over the limit/ }).click();
    const id = new URL(page.url()).pathname.split("/").at(-1);
    const workflow = () => call("workflows.get", { id }) as Promise<WorkflowView>;
    const comparison = page.getByLabel("Compare with", { exact: true });
    await expect(comparison).toHaveText("10");
    await comparison.fill("5");
    await comparison.blur();
    await expect
      .poll(async () => (await workflow()).definition.nodes?.find((n) => n.id === "limit")?.config)
      .toMatchObject({ rules: [{ to: "5" }] });
    await button("Check workflow").click();
    await expect(page.getByText("7 steps checked")).toBeVisible();
    await button("Make it live").click();
    await button("Run it").click();
    const published = await workflow();
    expect(published.next_at).toBeGreaterThan(Date.now());
    const start = page.getByRole("dialog", { name: "Run it now" });
    await expect(start.getByText(/The schedule stays the same/)).toBeVisible();
    await start.getByRole("button", { name: "Run it", exact: true }).click();
    await button("See what it needs").click();
    const count = page.getByRole("textbox", { name: "Bug count" });
    await expect(count).toBeVisible();
    const runId = new URL(page.url()).searchParams.get("run");
    const run = () => call("workflows.run_get", { id: runId }) as Promise<WorkflowRunView>;

    // Remove the live connection in another window while the run is still asking for input.
    const account = await page.context().newPage();
    await app.open(account, "/connections?panel=connector:github", ws);
    const disconnect = account.getByRole("button", { name: "Disconnect", exact: true });
    await disconnect.click();
    await expect(disconnect).toHaveCount(0);
    await account.close();
    expect(await accounts()).toEqual([]);

    // Seven only takes the parallel path with the owner's edited threshold.
    await count.fill("7");
    await button("Review count").click();
    await expect
      .poll(async () => (await run()).waits.map((w) => w.kind).sort())
      .toEqual(["approval", "connection"]);
    expect(writes).toEqual([]);
    await page.getByRole("group", { name: /^Log bug count/ }).click();
    await expect(page.getByRole("complementary", { name: "Details" })).toContainText(url);
    await button("Send it").click();
    await expect(page.getByRole("button", { name: /PUT.*Done/ })).toBeVisible();
    await expect.poll(run).toMatchObject({
      state: "waiting",
      waits: [{ node_id: "issues", kind: "connection", key: "connection:github" }],
      receipts: [{ run_id: runId, tool: "workflows.http", step: "log", state: "confirmed", attempts: 1 }],
    });
    const waiting = await run();
    expect(waiting).toMatchObject({
      id: runId,
      workflow_id: id,
      version: published.live_version,
      mode: "live",
    });
    const log = waiting.steps.find((s) => s.node_id === "log");
    expect(log).toMatchObject({ state: "done", attempt: 1, output: { body: { record: "review-1" } } });
    expect(waiting.steps.find((s) => s.node_id === "small")?.state).toBe("skipped");
    expect(waiting.steps.find((s) => s.node_id === "report")).toBeUndefined();
    expect(writes).toEqual([{ bugs: 7 }]);
    expect(reads).toEqual([]);
    await button("See what it needs").click();
    await expect(button("Connect it")).toBeVisible();
    await page.screenshot({ path: info.outputPath("waiting.png") });

    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    const restored = await run();
    expect(restored).toMatchObject({ id: runId, state: "waiting", waits: waiting.waits });
    expect(restored.steps.find((s) => s.node_id === "log")).toEqual(log);
    expect(restored.receipts).toEqual(waiting.receipts);
    expect(await accounts()).toEqual([]);
    expect(writes).toEqual([{ bugs: 7 }]);
    expect(reads).toEqual([]);

    // The direct setup form has no endpoint field. Route only its GitHub API address
    // to the local desk and check the saved address before entering the test token.
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "connections.start" && frame.input.connector === "github") {
          frame.input.config = { ...frame.input.config, base_url: base };
          server.send(JSON.stringify(frame));
        } else server.send(raw);
      });
    });
    await app.open(page, "/workflows/runs/" + runId, ws);
    await button("See what it needs").click();
    await expect(page.getByText("GitHub is not connected yet.", { exact: true })).toBeVisible();
    await button("Connect it").click();
    await button("Advanced setup for direct workflows").click();
    const dialog = page.getByRole("dialog", { name: "Connect GitHub" });
    await dialog.getByRole("button", { name: "Start", exact: true }).click();
    const token = dialog.getByLabel("Personal access token");
    await expect(token).toBeVisible();
    const signingIn = await accounts();
    expect(signingIn).toMatchObject([{ state: "signing_in", method: "api_key", config: { base_url: base } }]);
    const replacement = signingIn[0]!.id;
    expect(replacement).not.toBe(first.connection_id);
    await token.fill("local-replacement");
    await dialog.getByRole("button", { name: "Connect", exact: true }).click();
    await dialog.getByRole("button", { name: "Done" }).click();
    await expect.poll(async () => (await run()).state).toBe("done");
    expect(await accounts()).toMatchObject([{ id: replacement, state: "ready" }]);

    await page.goto(app.url + "/workflows/runs/" + runId);
    await page.getByRole("group", { name: /^Release summary/ }).click();
    await expect(page.getByText("Fix print margins", { exact: true })).toBeVisible();
    await expect(page.getByText("review-1", { exact: true })).toBeVisible();
    await page.getByRole("group", { name: /^Log bug count/ }).click();
    await expect(page.getByText("Done outside Chausar")).toBeVisible();
    await expect(page.getByRole("button", { name: /PUT.*Done/ })).toBeVisible();
    await page.screenshot({ path: info.outputPath("confirmed.png") });

    const done = await run();
    expect((await workflow()).next_at).toBe(published.next_at);
    expect(done.output).toEqual({ record: "review-1", issue: "Fix print margins" });
    expect(done.steps.find((s) => s.node_id === "log")).toEqual(log);
    expect(done.receipts).toEqual(waiting.receipts);
    expect(await call("receipts.list", {})).toEqual(waiting.receipts);
    expect(done.steps.find((s) => s.node_id === "issues")).toMatchObject({
      id: waiting.waits[0]!.step_id,
      state: "done",
    });
    expect(
      ((await call("workflows.runs", { workflow_id: id })) as WorkflowRunsPage).runs.map((r) => r.id),
    ).toEqual([runId]);
    expect(writes).toEqual([{ bugs: 7 }]);
    expect(reads).toEqual([expect.stringContaining("state=open")]);
  } finally {
    service.close();
  }
});

for (const language of ["en", "hi"] as const) {
  test(`keep generated list values and schedule settings across edits, undo and reload (${language})`, async ({
    fresh: app,
    page,
  }) => {
    const ws = await app.workspace("Batch desk");
    const hi = language === "hi";
    const prompt = "Collect the regions North and East on weekday mornings.";
    const definition = {
      nodes: [
        {
          id: "start",
          kind: "trigger",
          title: "Desk start",
          config: {
            on: "schedule",
            schedule: { cron: "0 9 * * 1-5" },
            catch_up: "skip",
            skip_if_running: true,
          },
        },
        { id: "each", kind: "each", title: "Regions", config: { items: ["North", "East"], concurrency: 2 } },
        { id: "item", kind: "transform", config: { value: "{{ item }}" } },
        { id: "finish", kind: "end", config: { result: "{{ nodes.each.output.results }}" } },
      ],
      edges: [
        { from: "start", to: "each" },
        { from: "each", port: "item", to: "item" },
        { from: "each", port: "done", to: "finish" },
      ],
    };
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    app.ai.turns = [
      {
        when: prompt,
        steps: [
          () => ({
            text: JSON.stringify({
              title: "Batch review",
              explanation: prompt,
              questions: [],
              definition: JSON.stringify(definition),
            }),
          }),
        ],
      },
    ];
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      lookedAround: [ws],
    });
    await page.setViewportSize({ width: 1550, height: 940 });
    await app.open(page, "/workflows", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button(hi ? "नया वर्कफ़्लो" : "New workflow").click();
    await page.getByLabel(hi ? "क्या होना चाहिए, और कब?" : "What should happen, and when?").fill(prompt);
    await button(hi ? "तैयार करें" : "Write it").click();
    await expect(page.getByRole("heading", { name: "Batch review" })).toBeVisible();
    await button(hi ? "इसे रखें" : "Keep it").click();
    await expect(button(hi ? "चालू करें" : "Make it live")).toBeVisible();
    const id = new URL(page.url()).pathname.split("/").at(-1);
    const saved = async () => ((await app.call("workflows.get", { id }, ws)) as WorkflowView).definition;
    await page.getByRole("group", { name: /^Desk start/ }).click();
    await button(hi ? "समय-सारणी जोड़ें" : "Add schedule").click();
    const second = page.getByRole("group", { name: hi ? "समय-सारणी 2" : "Schedule 2", exact: true });
    const time = second.getByLabel(hi ? "समय" : "At", { exact: true });
    await time.fill("16:35");
    await button(hi ? "वापस लें" : "Undo").click();
    await expect(time).toHaveValue("17:00");
    await button(hi ? "फिर से करें" : "Redo").click();
    await expect(time).toHaveValue("16:35");
    await page.getByLabel(hi ? "समय क्षेत्र" : "Time zone").fill("Asia/Kolkata");
    await page.getByRole("group", { name: /^Regions/ }).click();
    const list = page.getByLabel(hi ? "सूची" : "The list", { exact: true });
    const apply = button(hi ? "मान लागू करें" : "Apply input");
    expect(JSON.parse(await list.inputValue())).toEqual(["North", "East"]);
    await list.fill('["North",');
    await expect(apply).toBeDisabled();
    await expect.poll(saved).toMatchObject({
      nodes: [
        {
          config: {
            schedule: { crons: ["0 9 * * 1-5", "35 16 * * *"], timezone: "Asia/Kolkata" },
            catch_up: "skip",
            skip_if_running: true,
          },
        },
        { config: { items: ["North", "East"], concurrency: 2 } },
        definition.nodes[2],
        definition.nodes[3],
      ],
      edges: definition.edges,
    });
    await list.fill('["North","West"]');
    await apply.click();
    await expect
      .poll(async () => (await saved()).nodes?.find((n) => n.id === "each")?.config)
      .toMatchObject({ items: ["North", "West"], concurrency: 2 });
    await page.reload();
    await page.getByRole("group", { name: /^Regions/ }).click();
    expect(JSON.parse(await list.inputValue())).toEqual(["North", "West"]);
    await page.getByRole("group", { name: /^Desk start/ }).click();
    await expect(time).toHaveValue("16:35");
  });
}
