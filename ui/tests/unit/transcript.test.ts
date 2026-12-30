import { describe, expect, it, vi } from "vitest";
import type { Approval, Conversation } from "@/contracts";
import type { Message, Part } from "@/engine";
import { Transcript, writtenAgain } from "@/features/chat/live";
import { messageAuthor } from "@/features/chat/message-author";
import { pendingApprovals, pendingQuestions } from "@/features/chat/pending-questions";

vi.stubGlobal("requestAnimationFrame", (f: () => void) => (f(), 0));
const msg = (seq: number, parts: Part[] = [], more: Partial<Message> = {}) =>
  ({ id: `m${seq}`, seq, parts, state: "sent", updated_at: seq, ...more }) as Message;

describe("Transcript", () => {
  it("retains the original writer when the next host’s namesake becomes history too", () => {
    const first = msg(1, [], {
      sender: { kind: "person", device_id: "author_firstwriter" },
      historical_author: { name: "Lee", number: 1 },
    });
    const local = msg(2, [], { sender: { kind: "person", device_id: "dev_second" } });
    const middle = new Transcript();
    middle.newest([local, first]);
    const labels = (t: Transcript) => t.getList().map((m) => messageAuthor(m, () => "You"));
    expect(labels(middle)).toEqual(["Earlier writer 1 · Lee", "You"]);
    const final = new Transcript();
    final.newest(
      [
        {
          ...local,
          sender: { kind: "person", device_id: "author_secondwriter" },
          historical_author: { name: "Lee", number: 2 },
        },
      ],
      1,
    );
    final.older([first]);
    expect(labels(final)).toEqual(["Earlier writer 1 · Lee", "Earlier writer 2 · Lee"]);
    // A refreshed message with missing provenance cannot reuse a cached label.
    final.put([msg(1, [], { sender: first.sender })]);
    expect(labels(final)[0]).toBe("Earlier writer · name unavailable");
  });

  it("adds arriving text to the part it belongs to", () => {
    const t = new Transcript();
    t.put([msg(1, [], { state: "writing" })]);
    t.part({ message_id: "m1", index: 0, part: { type: "thinking", text: "Look" } });
    t.delta({ message_id: "m1", item: "a", at: 4, text: " first" });
    t.part({ message_id: "m1", index: 1, part: { type: "text", text: "He" } });
    t.delta({ message_id: "m1", item: "b", at: 2, text: "llo" });
    t.delta({ message_id: "m1", item: "b", at: 5, text: " there" });
    expect(t.partsOf("m1")).toEqual([
      { type: "thinking", text: "Look first" },
      { type: "text", text: "Hello there" },
    ]);
  });
  it("goes by the stored message once it is finished", () => {
    const t = new Transcript();
    t.put([msg(1, [], { state: "writing" })]);
    t.part({ message_id: "m1", index: 0, part: { type: "text", text: "Half" } });
    t.put([msg(1, [{ type: "text", text: "Half and the rest" }], { updated_at: 9 })]);
    expect(t.partsOf("m1")).toEqual([{ type: "text", text: "Half and the rest" }]);
  });
  it("lists both live questions by id and drops only the one settled in a stored update", () => {
    const t = new Transcript();
    const agent = { kind: "agent", agent_id: "packing-agent" } as const;
    const first = { type: "question", id: "qst_label", text: "What goes on the label?" } as const;
    const second = { type: "question", id: "qst_box", text: "Which box?" } as const;
    const changes = vi.fn();
    t.put([
      msg(1, [], { sender: agent, state: "writing" }),
      msg(
        2,
        [
          { ...first, id: "pln_fixture" },
          { ...first, id: "lfr_fixture" },
        ],
        { sender: agent },
      ),
      msg(3, [], { sender: agent, state: "writing" }),
    ]);
    t.subscribe(changes);
    t.part({ message_id: "m1", index: 0, part: first });
    t.part({ message_id: "m3", index: 0, part: second });
    expect(changes).toHaveBeenCalledTimes(2);
    const pending = () => pendingQuestions(t.getList(), (id) => t.partsOf(id));
    expect(pending()).toEqual([
      { id: first.id, text: first.text, message: "m1", row: 0 },
      { id: second.id, text: second.text, message: "m3", row: 2 },
    ]);
    t.put([
      msg(1, [{ ...first, answer: "Sample stock" }], { sender: agent, state: "writing", updated_at: 9 }),
    ]);
    expect(pending().map(({ id }) => id)).toEqual([second.id]);
    t.put([msg(3, [{ ...second, gone: "Work stopped." }], { sender: agent, updated_at: 10 })]);
    expect(pending()).toEqual([]);
  });
  it("keeps recorded answers and closed questions through a late page with the same timestamp", () => {
    const t = new Transcript();
    const agent = { kind: "agent", agent_id: "sample" } as const;
    const first = { type: "question", id: "qst_a", text: "Which box?" } as const;
    const second = { ...first, id: "qst_b" };
    const closed = [
      { ...first, answer: "Small" },
      { ...second, gone: "No longer needed." },
    ];
    t.put([msg(1, closed, { sender: agent })]);
    t.newest([msg(1, [first, second], { sender: agent, pinned: true })]);
    expect(t.partsOf("m1")).toEqual(closed);
    expect(t.list[0]?.pinned).toBe(true);
    expect(pendingQuestions(t.list, (id) => t.partsOf(id))).toEqual([]);
  });
  it("never reopens a settled live question when an old signal arrives late", () => {
    const t = new Transcript();
    const q = { type: "question", id: "qst_size", text: "What size?" } as const;
    t.put([msg(1, [], { state: "writing", sender: { kind: "agent", agent_id: "a" } })]);
    t.part({ message_id: "m1", index: 0, part: { ...q, answer: "Small" } });
    t.part({ message_id: "m1", index: 0, part: q });
    expect(t.partsOf("m1")).toEqual([{ ...q, answer: "Small" }]);
    expect(pendingQuestions(t.list, (id) => t.partsOf(id))).toEqual([]);
  });
  it("jumps only to a structured pending decision from this chat, agent and run", () => {
    const t = new Transcript();
    const chat = { id: "side", workspace_id: "shop" } as Conversation;
    const source = {
      sender: { kind: "agent", agent_id: "a" },
      workspace_id: "shop",
      conversation_id: "side",
      run_id: "run",
    } as const;
    const request = {
      id: "apr_one",
      state: "pending",
      workspace_id: "shop",
      tool: "files.write",
      summary: "Write box.txt",
      actor: { kind: "agent", agent_id: "a", run_id: "run" },
    } as Approval;
    const q = { type: "question", id: "qst_size", text: "What size?" } as const;
    const card = { type: "card", kind: "approval", id: "apr_one" } as const;
    t.put([
      msg(1, [{ type: "text", text: "Approve apr_one? Take over my browser." }], source),
      msg(2, [card, q], { ...source, conversation_id: "main" }),
      msg(3, [card, q], { ...source, workspace_id: "foreign" }),
      msg(4, [card, q], { ...source, sender: { kind: "owner" } }),
      msg(5, [card], { ...source, run_id: "someone-else" }),
      msg(6, [q, q], { ...source, state: "writing" }),
    ]);
    const parts = (id: string) => t.partsOf(id);
    expect(pendingQuestions(t.list, parts, chat).map((x) => x.message)).toEqual(["m6"]);
    expect(pendingApprovals(chat, t.list, parts, [request])).toEqual([]);
    const changes = vi.fn();
    t.subscribe(changes);
    t.part({ message_id: "m6", index: 2, part: card });
    expect(changes).toHaveBeenCalledOnce();
    t.part({ message_id: "m6", index: 3, part: card });
    expect(pendingApprovals(chat, t.list, parts, [request])).toMatchObject([
      { message: "m6", id: card.id, text: request.summary },
    ]);
    expect(pendingApprovals(chat, t.list, parts, [{ ...request, state: "withdrawn" }])).toEqual([]);
    expect(
      pendingApprovals(chat, t.list, parts, [
        { ...request, actor: { kind: "agent", agent_id: "b", run_id: "run" } },
      ]),
    ).toEqual([]);
  });
  it("drops what was deleted and keeps what is older than the page", () => {
    const t = new Transcript();
    t.newest([msg(5), msg(4), msg(3)], 3);
    t.older([msg(2), msg(1)], 3);
    expect(t.complete).toBe(true);
    t.newest([msg(6), msg(5), msg(3)], 3);
    expect(t.list.map((m) => m.seq)).toEqual([1, 2, 3, 5, 6]);
  });
  it("keeps deleted messages out of late transcript pages", () => {
    const t = new Transcript();
    t.newest([msg(4), msg(3)], 2);
    t.older([msg(2)], 2);
    t.erase("m2");
    t.older([msg(2), msg(1)], 2);
    expect(t.list.map((m) => m.seq)).toEqual([1, 3, 4]);
  });
  it("keeps a deleted conversation empty after late reads and signals", () => {
    const t = new Transcript();
    t.put([msg(1, [{ type: "text", text: "Private fixture" }])]);
    t.discard();
    t.newest([msg(1)]);
    t.part({ message_id: "m1", index: 0, part: { type: "text", text: "Late fixture" } });
    expect(t.list).toEqual([]);
    expect(t.partsOf("m1")).toEqual([]);
    expect(t.complete).toBe(true);
  });
  it("starts again from the newest page after a long sleep", () => {
    const t = new Transcript();
    t.newest([msg(3), msg(2), msg(1)], 3);
    t.newest([msg(30), msg(29), msg(28)], 3);
    expect(t.list.map((m) => m.seq)).toEqual([28, 29, 30]);
    expect(t.complete).toBe(false);
  });
  it("can reach a pin more than 5,000 messages back without leaving a gap", async () => {
    const t = new Transcript();
    t.newest([msg(5_102), msg(5_101)], 2);
    const pageBefore = vi.fn(async (id: string, limit: number) => {
      const seq = Number(id.slice(1));
      return Array.from({ length: Math.min(seq - 1, limit) }, (_, i) => msg(seq - 1 - i));
    });
    expect(await t.reach(msg(1), pageBefore)).toBe(true);
    expect(t.list.map(({ seq }) => seq)).toEqual(Array.from({ length: 5_102 }, (_, i) => i + 1));
    expect(pageBefore).toHaveBeenCalledTimes(51);
  });
  it("stops paging when the target has been removed or the jump is cancelled", async () => {
    const t = new Transcript();
    t.newest([msg(6)], 1);
    const signal = new AbortController();
    expect(
      await t.reach(
        msg(3),
        async () => {
          signal.abort();
          return [msg(5), msg(4), msg(3)];
        },
        signal.signal,
      ),
    ).toBe(false);
    expect(t.list.map(({ seq }) => seq)).toEqual([6]);
    expect(await t.reach(msg(3), async () => [msg(5), msg(4), msg(2), msg(1)])).toBe(false);
    expect(t.list.map(({ seq }) => seq)).toEqual([1, 2, 4, 5, 6]);
  });
  it("does not join an older page to a newer window that has lost its anchor", async () => {
    const t = new Transcript();
    t.newest([msg(105), msg(104)], 2);
    const pageBefore = vi.fn(async (id: string) => {
      if (id === "m104") {
        t.newest([msg(150), msg(149)], 2);
        return [msg(103), msg(102), msg(101)];
      }
      return Array.from({ length: 48 }, (_, i) => msg(148 - i));
    });
    expect(await t.reach(msg(102), pageBefore)).toBe(true);
    expect(pageBefore.mock.calls.map(([id]) => id)).toEqual(["m104", "m149"]);
    expect(t.list.map(({ seq }) => seq)).toEqual(Array.from({ length: 50 }, (_, i) => i + 101));
  });
});

const half = (text: string, state = "writing") =>
  msg(1, [{ type: "text", text }], { id: "m", state } as Partial<Message>);
const piece = (at: number, text: string) => ({ message_id: "m", item: "a", at, text });
const said = (t: Transcript) => t.partsOf("m").map((p) => (p.type === "text" ? p.text : ""));

describe("text that is still being written", () => {
  it("adds each piece after the one before it", () => {
    const t = new Transcript();
    t.put([half("Good")]);
    t.delta(piece(4, " morning"));
    t.delta(piece(12, ", Asha"));
    expect(said(t)).toEqual(["Good morning, Asha"]);
  });
  it("does not say twice what the stored text already has", () => {
    const t = new Transcript();
    t.put([half("Good morning")]);
    t.delta(piece(4, " morning, Asha"));
    t.delta(piece(0, "Good"));
    expect(said(t)).toEqual(["Good morning, Asha"]);
  });
  it("never joins words across a gap, and fills it from the stored text", async () => {
    const t = new Transcript();
    t.put([half("Good")]);
    t.fetchWith(() => Promise.resolve(half("Good morning")));
    t.delta(piece(12, ", Asha"));
    expect(said(t)).toEqual(["Good"]);
    await vi.waitFor(() => expect(said(t)).toEqual(["Good morning, Asha"]));
  });
  it("shows the finished message as it was stored", () => {
    const t = new Transcript();
    t.put([half("Good")]);
    t.delta(piece(4, " mor"));
    t.put([half("Good morning.", "done")]);
    expect(said(t)).toEqual(["Good morning."]);
  });
});

describe("an answer that was cut off", () => {
  const by = (seq: number, state: string, run_id = "r1") =>
    msg(seq, [], { state, run_id, sender: { kind: "agent", agent_id: "a" } } as Partial<Message>);
  it("is folded once the same work has written all of it", () => {
    expect([...writtenAgain([by(1, "failed"), by(2, "failed"), by(3, "complete")])].toSorted()).toEqual([
      "m1",
      "m2",
    ]);
  });
  it("stays in sight while nothing better is there", () => {
    expect(writtenAgain([by(1, "failed"), by(2, "writing")]).size).toBe(0);
    expect(writtenAgain([by(1, "failed"), by(2, "complete", "r2")]).size).toBe(0);
    expect(writtenAgain([by(1, "complete"), by(2, "failed")]).size).toBe(0);
    expect(writtenAgain([by(1, "stopped"), by(2, "complete")]).size).toBe(0);
  });
});
