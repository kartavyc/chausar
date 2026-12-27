import { expect, it } from "vitest";
import type { Message, Run } from "@/contracts";
import { recentAnswers } from "@/features/chat/chat-model-answers";

const backup = {
  id: "first",
  agent_id: "one",
  conversation_id: "side",
  state: "done",
  ended_at: 20,
  choice: { provider_id: "other" },
  tried: ["desk", "second"],
} as Run;
const next = { ...backup, id: "later", choice: { provider_id: "desk" }, tried: [], created_at: 21 };
const reply = (run: Run) =>
  ({
    sender: { kind: "agent", agent_id: run.agent_id },
    conversation_id: "side",
    state: "complete",
    run_id: run.id,
    provenance: { provider: run.choice.provider_id },
  }) as Message;
const history = (later: Run, earlier: Run) =>
  recentAnswers("side", [reply(later), reply(earlier)], [later, earlier]);

it("only a later answer from the first failed provider for that agent is a return", () => {
  expect(history(next, backup)[0]?.returned).toBe(true);
  for (const change of [
    { agent_id: "two" },
    { created_at: 19 },
    { choice: { provider_id: "second" } },
    { tried: ["third"] },
  ])
    expect(history({ ...next, ...change }, backup)[0]?.returned).toBe(false);
  expect(history(next, { ...backup, conversation_id: "main" })).toHaveLength(1);
  expect(history(next, { ...backup, state: "failed" })).toHaveLength(1);
});

it("partial turns and missing evidence cannot become historical fallback claims", () => {
  const earlier = reply(backup);
  for (const message of [
    { ...earlier, state: "writing" as const },
    { ...earlier, provenance: null },
    { ...earlier, conversation_id: "main" },
  ])
    expect(recentAnswers("side", [message], [backup])).toEqual([]);
  const actual = { ...earlier, provenance: { provider: "desk", model: "reported" } };
  expect(recentAnswers("side", [actual, earlier], [backup])).toMatchObject([
    { provider: "desk", model: "reported", tried: [], returned: false },
  ]);
});
