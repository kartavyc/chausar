import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { McpServer, McpTool, Message, RunCall, ToolCall } from "@/contracts";
import { ChatTasks, TaskCard } from "@/features/t3-code/card";
import { follow, type Scope } from "@/features/t3-code/follow";
import { connection, request, safeMessage, snapshot, taskFrom } from "@/features/t3-code/task";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  owner: true,
  host: true,
  call: vi.fn(),
  servers: [] as McpServer[],
  calls: [] as RunCall[],
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio", state: "active" }),
  useHasAll: () => true,
  useCall: () => fixture.call,
  useOp: (op: string) => ({
    data:
      op === "people.me"
        ? { role: "owner", host_owner: fixture.host }
        : op === "runs.calls"
          ? fixture.calls
          : fixture.servers,
  }),
}));
const revision = "b".repeat(64);
function tool(kind: string, fields: string[]): McpTool {
  return {
    name: "t3_thread_" + kind,
    tool: "mcp.lab.t3_thread_" + kind,
    effect: kind === "read" ? "fetch" : "send",
    classified: kind === "read",
    access_id: "access_" + kind,
    definition: "scope_" + kind,
    description: "private metadata",
    input_schema: { type: "object", properties: Object.fromEntries(fields.map((f) => [f, {}])) },
  };
}
const launch = tool("launch", ["environmentId", "message"]);
const read = tool("read", ["environmentId", "threadId", "limit", "runLimit", "maxCharsPerItem"]);
const send = tool("send", ["environmentId", "threadId", "message", "mode", "clientRequestId"]);
const server: McpServer = {
  id: "mcp_lab",
  workspace_id: "studio",
  name: "lab",
  title: "private label",
  state: "ready",
  origin: "owner",
  enabled: true,
  signed_in: false,
  own_client: false,
  transport: { kind: "http", url: "https://lab.example.invalid/mcp", headers: { Authorization: "" } },
  tools: [launch, read, send],
  created_at: 1,
  updated_at: 2,
};
const result = (tool: McpTool, data: unknown) => ({
  server: server.title,
  untrusted: true,
  text: "private content",
  structured: data,
  t3_origin: { server_id: server.id, access_id: tool.access_id, revision },
});
const launched = {
  threadId: "thread-1",
  runId: "run-1",
  status: "preparing",
  link: "https://private.example.invalid",
  title: "private title",
  message: "private message",
};
const saved: RunCall = {
  id: "call",
  run_id: "local",
  state: "done",
  name: launch.tool,
  title: "task",
  turn: 1,
  created_at: 2,
  updated_at: 3,
  effect: "send",
  input: { environmentId: "env-1", message: "private question" },
  output: result(launch, launched),
};
const task = taskFrom(saved)!;
const scope: Scope = { task, workspace: "studio", tools: connection(task, "studio", [server])! };
const finished = { state: "completed", run: "run-1", canReply: true } as const;
const status = (state: string) => ({
  thread: {
    threadId: "thread-1",
    latestRunId: "run-1",
    activeRunId: state === "running" ? "run-1" : null,
    status: state,
  },
  recentRuns: [{ runId: "run-1", status: state }],
});
const check = (state: string) => result(read, status(state));
const language = prefs.get().language;
beforeEach(() => {
  fixture.owner = true;
  fixture.host = true;
  fixture.servers = [structuredClone(server)];
  fixture.calls = [saved];
  fixture.call.mockReset();
  prefs.set((p) => ({ ...p, language: "en" }));
});
afterEach(() => {
  vi.useRealTimers();
  prefs.set((p) => ({ ...p, language }));
});
describe("T3 Code task cards", () => {
  it("shows only verified identifiers and localized status, with no automatic calls", () => {
    const message = {
      sender: { kind: "agent" },
      state: "complete",
      run_id: "local",
      workspace_id: "studio",
      parts: [{ type: "tool", name: launch.tool, state: "done" }],
    } as Message;
    const render = () => renderToStaticMarkup(<ChatTasks message={message} />);
    const html = render();
    for (const text of [
      "T3 Code task",
      "Preparing",
      "thread-1",
      "env-1",
      "run-1",
      "Check status",
      "up to 12 times",
    ])
      expect(html).toContain(text);
    for (const text of ["private", "https", "access_launch", revision, "Review follow-up"])
      expect(html).not.toContain(text);
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(render()).toContain("स्थिति जाँचें");
    fixture.host = false;
    expect(render()).toBe("");
    fixture.host = true;
    fixture.owner = false;
    expect(render()).toBe("");
    fixture.owner = true;
    fixture.calls = [{ ...saved, run_id: "another" }];
    expect(render()).toBe("");
    expect(fixture.call).not.toHaveBeenCalled();
  });
  it("places an approved result only with its matching decision and keeps uncertain calls hidden", () => {
    const message = {
      sender: { kind: "agent" },
      state: "complete",
      workspace_id: "studio",
      run_id: "local",
      parts: [
        { type: "tool", name: launch.tool, state: "waiting" },
        { type: "card", kind: "approval", id: "review-one" },
      ],
    } as Message;
    const render = () => renderToStaticMarkup(<ChatTasks message={message} />);
    fixture.calls = [{ ...saved, approval_id: "review-two" }];
    expect(render()).toBe("");
    fixture.calls = [{ ...saved, approval_id: "review-one", state: "lost" }];
    expect(render()).toBe("");
    fixture.calls = [{ ...saved, approval_id: "review-one" }];
    expect(render()).toContain("T3 Code task");
  });

  it("uses the step only to disambiguate two launches in one run", () => {
    const output =
      '<outside source="mcp.lab.t3_thread_launch">\n' + JSON.stringify(saved.output) + "\n</outside>";
    const message = {
      sender: { kind: "agent" },
      state: "complete",
      workspace_id: "studio",
      run_id: "local",
      parts: [{ type: "tool", name: launch.tool, state: "done", output }],
    } as Message;
    fixture.calls = [
      saved,
      { ...saved, id: "second", output: result(launch, { ...launched, threadId: "other-thread" }) },
    ];
    const html = renderToStaticMarkup(<ChatTasks message={message} />);
    expect(html).toContain("thread-1");
    expect(html).not.toContain("other-thread");
  });

  it("keeps an unavailable account read-only, without switching by label", () => {
    fixture.servers = [{ ...server, id: "replacement" }];
    const html = renderToStaticMarkup(<TaskCard call={saved} />);
    expect(html).toContain("original account");
    expect(html).not.toContain("Check status");
    expect(html).not.toContain("private");
  });
  it("rejects unstamped, unrelated, untrusted text, invalid, and cross-environment results", () => {
    for (const change of [
      { state: "asked" },
      { state: "failed" },
      { name: "mcp.lab.t3_thread_launch_extra" },
      { output: { untrusted: true, structured: launched } },
      { output: { ...result(launch, launched), untrusted: false } },
      { output: result(launch, JSON.stringify(launched)) },
      { output: result(launch, { ...launched, threadId: "https://private.example.invalid" }) },
      { output: result(launch, { ...launched, environmentId: "elsewhere" }) },
      { input: { environmentId: "[redacted]" } },
    ] as Partial<RunCall>[])
      expect(taskFrom({ ...saved, ...change })).toBeUndefined();
    expect(taskFrom({ ...saved, input: {} })?.environment).toBeUndefined();
    expect(request(taskFrom({ ...saved, input: {} })!, read).input).not.toHaveProperty("environmentId");
  });
  it("accepts structured send and read results, tracking the recorded run through queued work", () => {
    const input = { environmentId: "env-1", threadId: "thread-1" };
    const sent = taskFrom({
      ...saved,
      input,
      name: send.tool,
      output: result(send, { runId: "run-1", status: "queued" }),
    });
    expect(sent?.initial.state).toBe("queued");
    const observed = taskFrom({ ...saved, input, name: read.tool, output: check("completed") });
    expect(observed?.initial).toEqual(finished);
    const data = status("running");
    data.thread.activeRunId = "run-2";
    data.thread.latestRunId = "run-2";
    data.recentRuns.unshift({ runId: "run-2", status: "running" });
    const inspect = () => snapshot(task, read, result(read, data), "run-1");
    expect(inspect()?.run).toBe("run-1");
    data.recentRuns[1]!.status = "completed";
    expect(inspect()?.run).toBe("run-2");
    data.recentRuns.pop();
    expect(inspect()).toBeUndefined();
    data.thread.threadId = "mismatch";
    expect(snapshot(task, read, result(read, data))).toBeUndefined();
  });
  it("rejects disabled, withheld, differently scoped, unsigned and misclassified tools", () => {
    expect(connection(task, "elsewhere", [server])).toBeUndefined();
    for (const change of [
      { enabled: false },
      { asking: {} },
      { restricted: true },
      { reconnect_epoch: "outage" },
      { state: "failed" },
      { offered: { current: false } },
      { tools: [launch, send] },
      { tools: [{ ...launch, access_id: "other" }, read, send] },
      { tools: [launch, { ...read, classified: false }, send] },
      { tools: [launch, { ...read, effect: "send" }, send] },
      { tools: [launch, { ...read, hint: "destructive" }, send] },
      { transport: { kind: "http", url: "https://lab.example.invalid/mcp" } },
    ] as Partial<McpServer>[])
      expect(connection(task, "studio", [{ ...server, ...change }])).toBeUndefined();
    expect(
      connection(task, "studio", [{ ...server, tools: [launch, read, { ...send, effect: "read" }] }])?.send,
    ).toBeUndefined();
    expect(
      snapshot(task, read, {
        ...check("completed"),
        t3_origin: { server_id: server.id, access_id: read.access_id, revision: "f".repeat(64) },
      }),
    ).toBeUndefined();
  });
});

function bridge(answer: (input: ToolCall) => unknown) {
  const requests: ToolCall[] = [];
  const call = async (op: string, input: ToolCall) => {
    if (op === "people.me") return { role: fixture.owner ? "owner" : "viewer", host_owner: fixture.host };
    if (op === "mcp.list") return fixture.servers;
    if (op !== "tools.call") throw new Error();
    requests.push(input);
    return answer(input);
  };
  return { call: call as Parameters<typeof follow>[0], requests };
}

describe("T3 Code status and owner-reviewed follow-ups", () => {
  it("bounds opt-in checks, never changes a queue and stops on cancellation", async () => {
    vi.useFakeTimers();
    const { call, requests } = bridge(() => check("queued"));
    const controller = new AbortController();
    const watch = () => follow(call, scope, task.initial, "watch", controller.signal, vi.fn());
    const done = watch();
    await vi.advanceTimersByTimeAsync(60000);
    expect(await done).toBe("limit");
    expect(requests).toHaveLength(12);
    expect(requests.every((r) => r.name === read.tool)).toBe(true);
    const interrupted = watch();
    await vi.advanceTimersByTimeAsync(1);
    controller.abort();
    await interrupted;
    await vi.advanceTimersByTimeAsync(60000);
    expect(requests).toHaveLength(13);
  });
  it("never overlaps a slow check and stops on a failed read", async () => {
    vi.useFakeTimers();
    const { call, requests } = bridge(
      () => new Promise((_, reject) => setTimeout(() => reject(new Error("private")), 12000)),
    );
    const update = vi.fn();
    const done = follow(call, scope, task.initial, "watch", new AbortController().signal, update);
    await vi.advanceTimersByTimeAsync(60000);
    expect(await done).toBe("unavailable");
    expect(requests).toHaveLength(1);
    expect(update).not.toHaveBeenCalled();
  });

  it.each(["completed", "idle", "failed", "cancelled", "interrupted", "rolled_back", "waiting", "unknown"])(
    "stops at %s",
    async (state) => {
      const { call, requests } = bridge(() => check(state));
      expect(await follow(call, scope, task.initial, "watch", new AbortController().signal, vi.fn())).toBe(
        "stopped",
      );
      expect(requests).toHaveLength(1);
    },
  );
  it("reads first then queues only the reviewed message through the same connection and environment", async () => {
    const { call, requests } = bridge((q) =>
      q.name === read.tool ? check("completed") : result(send, { runId: "run-2", status: "starting" }),
    );
    const update = vi.fn();
    expect(
      await follow(call, scope, finished, { reply: "Add a test" }, new AbortController().signal, update),
    ).toBe("accepted");
    expect(requests).toEqual([
      {
        name: read.tool,
        input: {
          threadId: "thread-1",
          environmentId: "env-1",
          limit: 1,
          runLimit: 50,
          maxCharsPerItem: 1,
          _chausarT3: revision + ":access_read",
        },
      },
      {
        name: send.tool,
        input: {
          threadId: "thread-1",
          environmentId: "env-1",
          message: "Add a test",
          mode: "queue",
          clientRequestId: "chausar-run-1",
          _chausarT3: revision + ":access_send",
        },
      },
    ]);
    expect(update).toHaveBeenLastCalledWith({ run: "run-2", state: "starting", canReply: false });
  });
  it("discards late reads and never sends after revocation, replacement or a hidden card", async () => {
    for (const change of ["device", "replacement", "closed", "definition"]) {
      fixture.host = true;
      fixture.servers = [structuredClone(server)];
      const controller = new AbortController();
      const update = vi.fn();
      const { call, requests } = bridge(() => {
        if (change === "device") fixture.host = false;
        if (change === "replacement") fixture.servers = [{ ...server, id: "replacement" }];
        if (change === "closed") controller.abort();
        if (change === "definition") fixture.servers[0]!.tools[2]!.access_id = "changed";
        return check("completed");
      });
      expect(await follow(call, scope, finished, { reply: "Add tests" }, controller.signal, update)).toBe(
        "unavailable",
      );
      expect(requests).toHaveLength(1);
      expect(update).not.toHaveBeenCalled();
    }
  });
  it("refuses a changed thread, a pending request and private or misleading text", async () => {
    for (const reply of [
      " ",
      "\u202etest",
      "password=fictional",
      "https://invalid.example/?key=demo",
      "a".repeat(4001),
    ])
      expect(safeMessage(reply)).toBe(false);
    const waiting = status("completed");
    Object.assign(waiting.thread, { pendingRequestCount: 1 });
    for (const state of [check("running"), result(read, waiting), check("failed")]) {
      const { call, requests } = bridge(() => state);
      expect(
        await follow(call, scope, finished, { reply: "Add tests" }, new AbortController().signal, vi.fn()),
      ).toBe("changed");
      expect(requests).toHaveLength(1);
    }
  });
  it("never retries or reports success on a lost send, mismatch or approval", async () => {
    for (const problem of ["lost", "different", "approval"]) {
      const { call, requests } = bridge((q) => {
        if (q.name === read.tool) return check("completed");
        if (problem === "different")
          return result(send, { threadId: "wrong", runId: "new", status: "running" });
        throw Object.assign(new Error("private provider error"), {
          code: problem === "lost" ? "timeout" : "approval_required",
        });
      });
      expect(
        await follow(call, scope, finished, { reply: "Test" }, new AbortController().signal, vi.fn()),
      ).toBe(problem === "approval" ? "approval" : "uncertain");
      expect(requests.filter((q) => q.name === send.tool)).toHaveLength(1);
    }
  });
});
