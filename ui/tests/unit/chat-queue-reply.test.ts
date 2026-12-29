import { describe, expect, it } from "vitest";
import type { ActiveRun, Conversation, QueuedMessage } from "../../src/contracts";
import { queueReplies, waitingReason } from "../../src/features/chat/queue-reply";

const a: ActiveRun = { id: "outline", agent_id: "a", state: "working", turn: 2, waiting_for: [] };
const b: ActiveRun = { ...a, id: "samples", agent_id: "b", turn: 1 };
const agents = new Map([
  ["a", { name: "Bina", lead: false, state: "active" as const }],
  ["b", { name: "Bina Das", lead: false, state: "active" as const }],
]);
const chat = { id: "room", kind: "group" as const, agent_ids: ["a", "b"], active: [a, b] };
const original = {
  id: "original",
  conversation_id: chat.id,
  sender: { kind: "agent" as const, agent_id: "b" },
};
const message = { conversation_id: chat.id, text: "Include the blue swatches" };
const targets = (text: string, active = chat.active) =>
  queueReplies({ ...chat, active }, { ...message, text }, agents, [original]).map(({ run }) => run);

describe("Adding a queued correction", () => {
  it("uses the longest name and the exact working turn regardless of ordering, quotes or email", () => {
    const text = "> @Bina wrote this\n(@BINA DAS) use oak@Bina.test, please @Bina Das";
    expect(targets(text)).toEqual([b]);
    expect(targets(text, [b, a])).toEqual([b]);
  });

  it("follows a reply in this chat, with explicit mentions taking precedence", () => {
    const reply = { ...message, reply_to: original.id };
    expect(queueReplies(chat, reply, agents, [original])).toEqual([{ run: b, name: "Bina Das" }]);
    expect(queueReplies(chat, { ...reply, text: "@Bina use oak" }, agents, [original])).toMatchObject([
      { run: a },
    ]);
    expect(queueReplies(chat, reply, agents, [])).toEqual([]);
    expect(queueReplies(chat, reply, agents, [{ ...original, conversation_id: "another" }])).toEqual([]);
  });

  it("never guesses a recipient when a name, active turn or team is ambiguous", () => {
    for (const text of ["@everyone", "@all", "@Bina and @Bina Das", "@Missing", "@Missing and @Bina"]) {
      expect(targets(text)).toEqual([]);
    }
    expect(targets("@Bina Das", [a, { ...b, turn: 0 }])).toEqual([]);
    expect(targets("@Bina Das", [a, { ...b, state: "queued" }])).toEqual([]);
    expect(targets("@Bina Das", [b, { ...b, id: "duplicate" }])).toEqual([]);
    const duplicate = new Map(agents).set("b", { name: "Bina", lead: false, state: "active" });
    expect(queueReplies(chat, { ...message, text: "@Bina" }, duplicate, [])).toEqual([]);
    expect(queueReplies(chat, message, new Map(), [])).toEqual([]);
    expect(targets(message.text)).toEqual([a, b]);
  });
});

describe("What keeps a message in line", () => {
  const open = { ...chat, state: "open" } as Conversation;
  const row = { ...message, state: "waiting", reason: "You asked for it to wait." } as QueuedMessage;
  it("changes the reason when an edit moves ahead and ignores held-after-stop rows", () => {
    expect(waitingReason(open, [row], 0, true)).toBe(row.reason);
    expect(waitingReason(open, [{ ...row, state: "held" }, row], 1, true)).toMatch(/earlier message/);
    expect(waitingReason(open, [{ ...row, state: "after_stop" }, row], 1, true)).toBe(row.reason);
    expect(waitingReason({ ...open, state: "paused" }, [row], 0, true)).toMatch(/resume/);
    expect(waitingReason(open, [{ ...row, state: "held" }], 0, true)).toBeUndefined();
  });
  it("does not reveal private admission reasons or guess which provider a queued request needs", () => {
    expect(waitingReason(open, [row], 0, false)).toBe("In line for a separate reply.");
    expect(waitingReason({ ...open, kind: "direct" }, [row], 0, false)).toBe(
      "Waiting for work in this chat to finish.",
    );
    const waiting = {
      ...open,
      active: [{ ...a, state: "waiting" as const, waiting_for: ["provider:private"] }],
    };
    for (const reason of ["provider:private", "http://debug.invalid", row.reason]) {
      expect(waitingReason(waiting, [{ ...row, reason }], 0, false)).toBe("In line for a separate reply.");
    }
    expect(waitingReason(waiting, [{ ...row, reason: "channel_capacity" }], 0, false)).toMatch(
      /other work in this channel/,
    );
  });
});
