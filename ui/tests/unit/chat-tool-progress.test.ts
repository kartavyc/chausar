import { expect, test } from "vitest";
import { requestHistory } from "@/features/chat/earlier-request";
import type { Message, Part, ToolPart } from "@/engine";
import {
  askedToConnect,
  connectionPending,
  laterReply,
  activityTools,
  activityWindow,
  settledRunDuration,
} from "@/features/chat/tool-progress";

const tool = (call: string): ToolPart => ({
  type: "tool",
  call,
  name: "files.list",
  title: "List files",
  state: "done",
});

test("limits live activity to the last six calls and preserves the complete trace for settled replies", () => {
  const calls = Array.from({ length: 8 }, (_, index) => tool(String(index + 1)));
  const tools = activityTools([
    { ...calls[0]!, state: "running" },
    { type: "thinking", text: "Fixture thinking" },
    ...calls,
    { ...tool("helper"), name: "provider_helper" },
  ]);
  expect(tools).toEqual(calls);
  expect(activityWindow(tools, true)).toEqual({ earlier: 2, shown: calls.slice(2) });
  expect(activityWindow(tools.slice(0, 6), true)).toEqual({ earlier: 0, shown: calls.slice(0, 6) });
  expect(activityWindow(tools, false)).toEqual({ earlier: 0, shown: calls });
});

const message: Message = {
  id: "fixture-reply",
  seq: 1,
  workspace_id: "fixture-workspace",
  conversation_id: "fixture-chat",
  sender: { kind: "agent", agent_id: "fixture-agent" },
  state: "complete",
  parts: [],
  run_id: "fixture-run",
  pinned: false,
  reactions: [],
  created_at: 5000,
  updated_at: 55_000,
};
const run = {
  id: message.run_id!,
  workspace_id: message.workspace_id,
  conversation_id: message.conversation_id,
  agent_id: "fixture-agent",
  state: "done",
  started_at: 1000,
  ended_at: 7500,
} as const;

test("uses only the matching settled run's start and end for the duration", () => {
  expect(settledRunDuration(message, run)).toBe(6500);
  expect(settledRunDuration(message, { ...run, ended_at: 1000 })).toBe(0);
  expect(settledRunDuration(message, { ...run, ended_at: 999 })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, started_at: null })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, ended_at: undefined })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, conversation_id: "different-chat" })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, workspace_id: "different-workspace" })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, id: "different-run" })).toBeUndefined();
  expect(settledRunDuration(message, { ...run, agent_id: "different-agent" })).toBeUndefined();
  expect(settledRunDuration({ ...message, state: "writing" }, run)).toBeUndefined();
  expect(settledRunDuration(message, { ...run, state: "waiting" })).toBeUndefined();
  expect(settledRunDuration({ ...message, state: "failed" }, run)).toBeUndefined();
  expect(settledRunDuration({ ...message, state: "failed" }, { ...run, state: "failed" })).toBe(6500);
});

test("a stale running event never replaces a final result, including after reloading history", () => {
  const final = { ...tool("work"), state: "failed" as const };
  const late = { ...final, state: "running" as const };
  const calls = [final, late, tool(""), tool("")];
  expect(activityTools(calls, false)).toEqual([final, tool(""), tool("")]);
  expect(activityTools(calls, true)).toEqual([final, tool(""), tool("")]);
});

test("only a later reply from the same writer and run supersedes this message", () => {
  const next = { ...message, id: "second-reply", seq: message.seq + 1 };
  expect(laterReply(message, [message, next])).toEqual(next);
  for (const changed of [
    { sender: { kind: "owner" as const } },
    { sender: { kind: "agent" as const, agent_id: "another-agent" } },
    { conversation_id: "other" },
    { workspace_id: "other" },
    { run_id: "other" },
    { seq: 0 },
  ])
    expect(laterReply(message, [message, { ...next, ...changed }])).toBeUndefined();
});

test("only a connection request with its wait and matching card gets a historical label", () => {
  const request: ToolPart = {
    ...tool("connect"),
    name: "connections.request",
    state: "failed",
    output: { status: "waiting_for_connection", connector: "openai", wait_id: "wait_fixture" },
  };
  const source: Message = {
    ...message,
    parts: [{ type: "card", kind: "connection", id: "openai:con_fixture" }],
  };
  expect(askedToConnect(source, [request])).toBe(true);
  expect(askedToConnect(message, [request])).toBe(false);
  expect(askedToConnect(source, [{ ...request, name: "gmail.search" }])).toBe(false);
  expect(
    askedToConnect(source, [
      { ...request, output: { status: "waiting_for_connection", connector: "openai" } },
    ]),
  ).toBe(false);
  expect(askedToConnect(source, [{ ...request, state: "interrupted" }])).toBe(false);
  expect(askedToConnect(source, [request, tool("other")])).toBe(false);
});

test("a later wait for the same service cannot revive an earlier private request", () => {
  const request: ToolPart = {
    ...tool("connect"),
    name: "connections.request",
    state: "waiting",
    output: { status: "waiting_for_connection", connector: "openai", wait_id: "wait_fixture" },
  };
  const source = { ...message, parts: [request] };
  const wait = {
    id: "wait_fixture",
    kind: "connection" as const,
    key: "connection:openai",
    created_at: 30,
    title: "OpenAI",
  };
  expect(connectionPending(source, "openai", { waiting: [wait] })).toBe(true);
  expect(connectionPending(source, "openai:con_other", { waiting: [wait] })).toBe(false);
  expect(connectionPending(source, "openai", { waiting: [{ ...wait, id: "wait_later" }] })).toBe(false);
  expect(connectionPending(source, "openai", { waiting: [] })).toBe(false);
});

test("only folds a settled standalone request, never mixed work or another message", () => {
  const text = { type: "text", text: "Keep these words exactly." } as const;
  const question = { type: "question", id: "qst_sample", text: "Choose.", answer: "Green" } as const;
  const card = { type: "card", kind: "connection", id: "openai" } as const;
  const request: ToolPart = {
    ...tool("connect"),
    name: "connections.request",
    state: "failed",
    output: { status: "waiting_for_connection", connector: "openai", wait_id: "wait_fixture" },
  };
  const history = (parts: Part[], changes: Partial<Message> = {}) =>
    requestHistory({ ...message, parts, ...changes }, parts);
  expect(history([question, text])).toBe("question");
  expect(history([card, request, text])).toBe("connection");
  expect(history([card, { ...request, state: "interrupted" }, text])).toBe("connection");
  expect(history([card, { ...request, state: "waiting" }, text])).toBeUndefined();
  expect(history([question, text], { state: "writing" })).toBeUndefined();
  expect(history([question, text], { sender: { kind: "owner" } })).toBeUndefined();
  expect(history([{ ...question, answer: null }, text])).toBeUndefined();
  expect(history([{ ...question, id: "pln_other" }, text])).toBeUndefined();
  expect(history([text, question])).toBeUndefined();
  expect(history([question, text, { ...question, id: "qst_open", answer: null }])).toBeUndefined();
  expect(history([card, request, tool("other"), text])).toBeUndefined();
  expect(history([{ ...card, id: "openai:invalid" }, request, text])).toBeUndefined();
  expect(history([{ ...card, id: "gmail" }, request, text])).toBeUndefined();
  expect(history([card, { ...request, name: "gmail.search" }, text])).toBeUndefined();
  expect(history([card, request, text, { type: "note", text: "More work" }])).toBeUndefined();
});
