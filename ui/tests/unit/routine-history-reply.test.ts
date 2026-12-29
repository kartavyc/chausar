import { describe, expect, it, vi } from "vitest";
import type { RoutineLog } from "@/contracts";
import { firstRoutineReply } from "@/features/routines/history-chat";

const log: RoutineLog = {
  id: 1,
  routine_id: "rtn_proofs",
  at: 1000,
  due_at: 1000,
  outcome: "done",
  source: "manual",
  run_id: "wfr_proofs",
};
const occurrence = {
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
  return { read, find: () => firstRoutineReply(call, entry, new AbortController().signal) };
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
      "conversations.get": [{ id: run.conversation_id }],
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
        "conversations.get": [{ id: run.conversation_id }],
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
