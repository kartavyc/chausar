import type { McpServer, McpTool, RunCall, ToolCall } from "@/contracts";
import { sensitive } from "../work/notebook";

const toolPattern = /^mcp\.([a-z0-9_]{1,128})\.t3_thread_(launch|read|send)$/;
export const taskTool = (name: string) => toolPattern.test(name);
const record = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === "object" && !Array.isArray(v);
const id = (v: unknown): v is string =>
  typeof v === "string" &&
  /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,127}$/.test(v) &&
  !/(?:bearer|token|password|secret|api[_-]?key)[_-]|[a-f0-9]{48,}/i.test(v) &&
  !sensitive(v);
export const safeMessage = (text: string) =>
  !!text.trim() &&
  text.length <= 4000 &&
  !sensitive(text) &&
  !/(?:--(?:token|password|api[_-]?key)\s+\S+|\b[a-f0-9]{48,}\b)|[\u202a-\u202e\u2066-\u2069\uD800-\uDFFF]|[?&](?:sig|key|auth|code|signature)=|\beyJ[\w-]+\.[\w-]+\.[\w-]+/iu.test(
    text,
  ) &&
  !text.includes("\0");

const states = [
  "queued",
  "preparing",
  "starting",
  "running",
  "waiting",
  "completed",
  "idle",
  "failed",
  "cancelled",
  "interrupted",
  "rolled_back",
] as const;
export type State = (typeof states)[number] | "unknown";
export type Snapshot = { state: State; run?: string; canReply: boolean };
function status(v: unknown): State {
  return states.find((state) => state === v) ?? "unknown";
}
export const working = (state: State) => ["queued", "preparing", "starting", "running"].includes(state);
function ended(state: State) {
  return ["completed", "idle", "failed", "cancelled", "interrupted", "rolled_back"].includes(state);
}
type Target = { thread: string; environment?: string };
export type Task = Target & {
  namespace: string;
  name: string;
  server: string;
  access: string;
  revision: string;
  initial: Snapshot;
};

function sameEnvironment(data: Record<string, unknown>, target: Target) {
  return data.environmentId == null || data.environmentId === target.environment;
}

// Never infer the fate of a run from another run on the same thread.
function inspect(data: Record<string, unknown>, target: Target, tracked?: string): Snapshot | undefined {
  const thread = data.thread;
  const list = data.recentRuns;
  if (
    !record(thread) ||
    thread.threadId !== target.thread ||
    !sameEnvironment(thread, target) ||
    !sameEnvironment(data, target) ||
    (data.threadId != null && data.threadId !== target.thread) ||
    !Array.isArray(list) ||
    list.length > 50 ||
    !list.every((r) => record(r) && id(r.runId) && typeof r.status === "string") ||
    new Set(list.map((r) => r.runId)).size !== list.length ||
    (thread.latestRunId !== null && !id(thread.latestRunId)) ||
    (thread.activeRunId != null && !id(thread.activeRunId)) ||
    (thread.pendingRequestCount != null &&
      (!Number.isSafeInteger(thread.pendingRequestCount) || Number(thread.pendingRequestCount) < 0)) ||
    typeof thread.status !== "string"
  )
    return;
  const latest = thread.latestRunId;
  const active = thread.activeRunId;
  let run = tracked ?? active ?? latest;
  if (!run) return { state: status(thread.status), canReply: false };
  const index = list.findIndex((r) => r.runId === run);
  if (index < 0) return;
  const next = list.findIndex((r) => r.runId === active);
  if (list[index].status === "completed" && next >= 0 && next < index && id(active)) run = active;
  const state = status(list.find((r) => r.runId === run)?.status);
  if (typeof thread.pendingRequestCount === "number" && thread.pendingRequestCount > 0)
    return { state: "waiting", run, canReply: false };
  return {
    state,
    run,
    canReply: ended(state) && ended(status(thread.status)) && !active && latest === run && index === 0,
  };
}

function envelope(value: unknown) {
  if (!record(value) || value.untrusted !== true || !record(value.structured) || !record(value.t3_origin))
    return;
  const { server_id: server, access_id: access, revision } = value.t3_origin;
  if (!id(server) || !id(access) || typeof revision !== "string" || !/^[a-f0-9]{64}$/.test(revision)) return;
  return { server, access, revision, data: value.structured };
}

// Use the saved engine call. Provider prose, links, and nested "origin" fields
// cannot choose a server or supply follow-up arguments.
export function taskFrom(call: RunCall): Task | undefined {
  const match = toolPattern.exec(call.name);
  const input = call.input;
  if (!match || !id(match[1]) || call.state !== "done" || !record(input)) return;
  const result = envelope(call.output);
  if (!result) return;
  const { server, access, revision, data } = result;
  const read = match[2] === "read";
  const launch = match[2] === "launch";
  const thread = launch ? data.threadId : input.threadId;
  const environment = input.environmentId;
  if (
    !id(thread) ||
    (environment !== undefined && !id(environment)) ||
    (data.threadId != null && data.threadId !== thread) ||
    (data.runId != null && !id(data.runId)) ||
    (!read && data.status != null && typeof data.status !== "string")
  )
    return;
  const target = { thread, environment };
  if (!sameEnvironment(data, target)) return;
  const initial = read
    ? inspect(data, target)
    : { state: status(data.status), run: data.runId ?? undefined, canReply: false };
  if (!initial || (!read && !("runId" in data && "status" in data))) return;
  return { ...target, namespace: match[1], name: call.name, server, access, revision, initial };
}

export function matchesTask(value: unknown, task: Task) {
  if (!record(value) || !record(value.structured)) return false;
  const data = value.structured;
  if (record(data.thread))
    return data.thread.threadId === task.thread && data.thread.latestRunId === task.initial.run;
  return data.threadId === task.thread && data.runId === task.initial.run;
}

type Tool = Pick<McpTool, "tool" | "access_id" | "effect" | "definition">;
export type Connection = { read: Tool; send?: Tool };
function tool(server: McpServer, name: string, fields: string[]): Tool | undefined {
  const found = server.tools.find((t) => t.name === name && t.tool === `mcp.${server.name}.${name}`);
  if (!found || !id(found.access_id) || found.hint === "destructive" || !record(found.input_schema)) return;
  const properties = found.input_schema.properties;
  if (!record(properties) || "_chausarT3" in properties || !fields.every((f) => Object.hasOwn(properties, f)))
    return;
  const { tool, access_id, effect, definition } = found;
  return { tool, access_id, effect, definition };
}

export function connection(task: Task, ws: string, servers: McpServer[]): Connection | undefined {
  const s = servers.find((s) => s.id === task.server && s.workspace_id === ws && s.name === task.namespace);
  if (
    !s ||
    !s.enabled ||
    s.restricted ||
    s.asking ||
    s.reconnect_epoch ||
    s.state !== "ready" ||
    (s.offered && !s.offered.current) ||
    s.transport.kind !== "http" ||
    s.transport.legacy_sse ||
    (!s.signed_in &&
      !Object.keys(s.transport.headers ?? {}).some((k) => k.toLowerCase() === "authorization")) ||
    !s.tools.some(
      (x) => x.tool === task.name && x.access_id === task.access && task.name.endsWith("." + x.name),
    )
  )
    return;
  const fields = task.environment ? ["threadId", "environmentId"] : ["threadId"];
  const read = tool(s, "t3_thread_read", [...fields, "limit", "runLimit", "maxCharsPerItem"]);
  if (
    !read ||
    !s.tools.some((t) => t.tool === read.tool && t.classified && ["read", "fetch"].includes(t.effect))
  )
    return;
  const send = tool(s, "t3_thread_send", [...fields, "message", "mode", "clientRequestId"]);
  return { read, send: send?.effect === "send" ? send : undefined };
}

export function request(task: Task, tool: Tool, reply?: { message: string; run: string }): ToolCall {
  return {
    name: tool.tool,
    input: {
      _chausarT3: `${task.revision}:${tool.access_id}`,
      threadId: task.thread,
      ...(task.environment && { environmentId: task.environment }),
      ...(reply
        ? { message: reply.message, mode: "queue", clientRequestId: "chausar-" + reply.run }
        : { limit: 1, runLimit: 50, maxCharsPerItem: 1 }),
    },
  };
}

export function snapshot(task: Task, tool: Tool, value: unknown, previous?: string): Snapshot | undefined {
  const answer = envelope(value);
  if (
    !answer ||
    answer.server !== task.server ||
    answer.access !== tool.access_id ||
    answer.revision !== task.revision
  )
    return;
  const data = answer.data;
  if (tool.tool.endsWith(".t3_thread_read")) return inspect(data, task, previous);
  if (
    !sameEnvironment(data, task) ||
    (data.threadId != null && data.threadId !== task.thread) ||
    !id(data.runId) ||
    data.runId === previous ||
    status(data.status) === "unknown"
  )
    return;
  return { state: status(data.status), run: data.runId, canReply: false };
}
