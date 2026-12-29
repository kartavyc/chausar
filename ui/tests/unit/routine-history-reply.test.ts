import { describe, expect, it, vi } from "vitest";
import type { RoutineLog, Run, WorkflowRunView } from "@/contracts";
import { firstRoutineReply, firstWebhookReply, responseChat } from "@/features/routines/history-chat";

const log: RoutineLog = {
  id: 1,
  routine_id: "rtn_proofs",
  at: 1000,
  due_at: 1000,
  outcome: "done",
  source: "manual",
  run_id: "wfr_proofs",
  chat_id: "cnv_proofs",
};
const occurrence = {
  routine_log: log,
  id: log.run_id,
  root_run_id: log.run_id,
  routine_id: log.routine_id,
  created_at: log.at,
  workspace_id: "ws_press",
  definition: { nodes: [{ id: "work", kind: "agent", config: { conversation_id: "cnv_proofs" } }] },
};
const run = {
  id: "run_press",
  kind: "ask",
  workspace_id: occurrence.workspace_id,
  conversation_id: "cnv_proofs",
  agent_id: "agt_reader",
  actor: { kind: "workflow", workflow_id: log.routine_id, run_id: log.run_id, step: "work" },
};
const chat = { id: run.conversation_id, workspace_id: run.workspace_id, origin: "owner" };
const message = (seq: number) => ({
  id: `msg_${seq}`,
  seq,
  workspace_id: run.workspace_id,
  conversation_id: run.conversation_id,
  run_id: run.id,
  state: "complete",
  sender: { kind: "agent", agent_id: run.agent_id },
  parts: [{ type: "text", text: `Proof ${seq}` }],
});

function reader(reads: Record<string, unknown[]>, entry: RoutineLog = log) {
  const read = vi.fn(async (op: string) => {
    const answers = reads[op];
    if (!answers?.length) throw new Error(`Unexpected read ${op}`);
    const next = answers.shift();
    if (next instanceof Error) throw next;
    return next;
  });
  const call = read as unknown as Parameters<typeof firstRoutineReply>[0];
  return { read, call, find: () => firstRoutineReply(call, entry, new AbortController().signal) };
}

describe("opening a routine reply", () => {
  it("pages past later chat and selects the earliest complete visible reply from the occurrence", async () => {
    const first = message(5);
    const { read, find } = reader({
      "workflows.run_get": [occurrence],
      "runs.list": [[run, { ...run, id: "run_unrelated", actor: { ...run.actor, run_id: "wfr_other" } }]],
      "messages.list": [
        [message(110), ...Array.from({ length: 99 }, (_, i) => ({ ...message(109 - i), run_id: null }))],
        [
          first,
          { ...message(4), run_id: "run_unrelated" },
          { ...message(3), parts: [{ type: "thinking", text: "Check the stock" }] },
          { ...message(2), state: "writing" },
          { ...message(1), sender: { kind: "owner" } },
        ],
      ],
      "conversations.get": [chat],
      "messages.get": [first],
    });
    await expect(find()).resolves.toEqual(first);
    expect(read).toHaveBeenCalledWith(
      "messages.list",
      expect.objectContaining({ conversation_id: run.conversation_id, before: "msg_11" }),
      expect.any(AbortSignal),
    );
    expect(read).toHaveBeenLastCalledWith("messages.get", { id: first.id }, expect.any(AbortSignal));
  });

  it("uses the actual chat if the approved ask changed the planned destination", async () => {
    const entry = { ...log, chat_id: run.conversation_id };
    const planned = {
      ...occurrence,
      routine_log: entry,
      definition: { nodes: [{ id: "work", kind: "agent", config: { conversation_id: "cnv_planned" } }] },
    };
    const { find, read } = reader(
      {
        "workflows.run_get": [planned],
        "runs.list": [[run]],
        "messages.list": [[message(1)]],
        "conversations.get": [chat],
        "messages.get": [message(1)],
      },
      entry,
    );
    await expect(find()).resolves.toEqual(message(1));
    expect(read).toHaveBeenCalledWith(
      "runs.list",
      expect.objectContaining({ conversation_id: run.conversation_id }),
      expect.any(AbortSignal),
    );
  });

  it("follows a dedicated thread when approval removed the original chat", async () => {
    const entry = { ...log, chat_id: undefined, thread_id: "cnv_separate" };
    const reply = { ...message(2), conversation_id: entry.thread_id };
    const { find, read } = reader(
      {
        "workflows.run_get": [{ ...occurrence, routine_log: entry }],
        "runs.list": [[run, { ...run, conversation_id: entry.thread_id }]],
        "messages.list": [[message(1), reply]],
        "conversations.get": [{ ...chat, id: entry.thread_id, kind: "work", routine_run_id: log.run_id }],
        "messages.get": [reply],
      },
      entry,
    );
    await expect(find()).resolves.toEqual(reply);
    expect(read).toHaveBeenCalledWith(
      "runs.list",
      expect.objectContaining({ conversation_id: entry.thread_id }),
      expect.any(AbortSignal),
    );
  });

  it("never falls back to the saved chat or an unscoped search without fresh evidence", async () => {
    for (const current of [undefined, { ...log, chat_id: null }, { ...log, thread_id: "cnv_other" }]) {
      const { find, read } = reader({ "workflows.run_get": [{ ...occurrence, routine_log: current }] });
      await expect(find()).resolves.toBeUndefined();
      expect(read).toHaveBeenCalledTimes(1);
    }
  });

  it("stops before reading chats if the recorded destination no longer matches", async () => {
    const entry = { ...log, chat_id: run.conversation_id };
    const { find, read } = reader(
      {
        "workflows.run_get": [{ ...occurrence, routine_log: { ...entry, chat_id: "cnv_other" } }],
      },
      entry,
    );
    await expect(find()).resolves.toBeUndefined();
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("refuses an audience change between listing the message and opening it", async () => {
    const { read, find } = reader({
      "workflows.run_get": [occurrence],
      "runs.list": [[run]],
      "messages.list": [[message(5)]],
      "conversations.get": [new Error("That is not in this workspace.")],
    });
    await expect(find()).rejects.toThrow("That is not in this workspace.");
    expect(read).not.toHaveBeenCalledWith("messages.get", expect.anything(), expect.anything());
  });
});

describe("a response to a webhook", () => {
  const step = {
    run_id: occurrence.id,
    kind: "agent",
    node_id: "respond",
    tag: "respond",
    iter: "",
    state: "done",
    pinned: false,
    output: { run_id: run.id },
  };
  const view = {
    ...occurrence,
    routine_id: null,
    routine_log: null,
    workflow_id: "wfl_order",
    mode: "live",
    state: "done",
    cause: { source: "webhook" },
    steps: [step],
    input: { run_id: "run_other" },
    output: { run_id: "run_other" },
  } as unknown as WorkflowRunView;
  const ask = {
    ...run,
    state: "done",
    actor: { ...run.actor, workflow_id: view.workflow_id, step: "respond" },
  } as Run;

  it("opens only the ask recorded on the completed step", async () => {
    const { call, read } = reader({
      "workflows.run_get": [view],
      "runs.get": [ask],
      "messages.list": [[{ ...message(1), run_id: "run_other" }, message(2)]],
      "conversations.get": [chat],
      "messages.get": [message(2)],
    });
    await expect(firstWebhookReply(call, view, chat.id, new AbortController().signal)).resolves.toEqual(
      message(2),
    );
    expect(read).toHaveBeenCalledWith("runs.get", { id: run.id }, expect.any(AbortSignal));
  });

  it("rejects a different workspace, occurrence, author, pinned output or changed chat", async () => {
    for (const edit of [
      { workspace_id: "ws_other" },
      { id: "run_other" },
      { kind: "chat" },
      { actor: { ...ask.actor, run_id: "wfr_other" } },
      { actor: { ...ask.actor, step: "work" } },
      { actor: { ...ask.actor, workflow_id: "wfl_other" } },
    ])
      expect(responseChat(view, { ...ask, ...edit } as Run)).toBeUndefined();
    expect(responseChat({ ...view, steps: [{ ...view.steps[0]!, pinned: true }] }, ask)).toBeUndefined();
    const { call, read } = reader({
      "workflows.run_get": [view],
      "runs.get": [{ ...ask, conversation_id: "cnv_other" }],
    });
    await expect(
      firstWebhookReply(call, view, chat.id, new AbortController().signal),
    ).resolves.toBeUndefined();
    expect(read).toHaveBeenCalledTimes(2);
  });

  it("does not open a private or revoked chat after paging", async () => {
    for (const change of [
      { origin: "model-client:retired" },
      { agent_access: "none" },
      { workspace_id: "ws_other" },
    ]) {
      const { call, read } = reader({
        "workflows.run_get": [view],
        "runs.get": [ask],
        "messages.list": [[message(1)]],
        "conversations.get": [{ ...chat, ...change }],
      });
      await expect(
        firstWebhookReply(call, view, chat.id, new AbortController().signal),
      ).resolves.toBeUndefined();
      expect(read).not.toHaveBeenCalledWith("messages.get", expect.anything(), expect.anything());
    }
  });
});
