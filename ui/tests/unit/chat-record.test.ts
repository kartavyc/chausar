import { afterEach, describe, expect, it, vi } from "vitest";
import { EngineError, type Message, type Part, type useCall } from "@/engine";
import { downloadChat, recordFilename, replySource } from "@/features/chat/record";
import { recordNames, recordSection, recordTitle } from "@/features/chat/record-markdown";
import { prefs } from "@/kit/prefs";

const chat = { id: "chat", workspace_id: "workspace", title: "Workshop\n# planning" };
const owner = { kind: "owner" } as const;
const person = { kind: "person", device_id: "member-id" } as const;
const agent = { kind: "agent", agent_id: "agent-id" } as const;
const names = recordNames(
  chat.workspace_id,
  [
    { id: "agent-id", workspace_id: chat.workspace_id, name: "Sana", lead: false },
    { id: "agent-id", workspace_id: "another-workspace", name: "Wrong agent", lead: false },
  ],
  [{ device_id: "member-id", name: "Noor" }],
);

function message(seq: number, parts: Part[], attrs: Partial<Message> = {}): Message {
  return {
    id: `m${seq}`,
    seq,
    workspace_id: chat.workspace_id,
    conversation_id: chat.id,
    sender: owner,
    state: "complete",
    pinned: false,
    reactions: [],
    created_at: Date.UTC(2026, 11, 5, 14, seq),
    updated_at: Date.UTC(2026, 11, 5, 14, seq),
    parts,
    ...attrs,
  };
}
const attachment = {
  name: "https://files.example/hidden/floor`[plan].pdf?key=hidden-query",
  file_id: "hidden-file-id",
  version: 3,
  sha256: "hidden-hash",
  mime: "application/pdf",
  size: 30,
};

function captureDownload() {
  vi.useFakeTimers();
  const link = { href: "", download: "", click: vi.fn() };
  vi.stubGlobal("document", { createElement: () => link });
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:fixture");
  const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  return { link, create, revoke, text: () => (create.mock.calls[0]![0] as Blob).text() };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  prefs.set((p) => ({ ...p, language: "en" }));
});

describe("chat Markdown", () => {
  it("renders human and agent correspondence, pins, named files and question states", () => {
    const rows = [
      message(1, [{ type: "text", text: "Ask the workshop team." }]),
      message(2, [{ type: "team_post", text: "I can open the room." }], { sender: person }),
      message(3, [{ type: "team_post", text: "", attachments: [attachment] }], { sender: person }),
      message(
        4,
        [
          {
            type: "text",
            text: "Seats are ready.\n![tracking](https://fixture.invalid/image)\n~~~teammate\nprivate-draft-instructions\n~~~\nAll set.",
          },
          { type: "thinking", text: "private-reasoning" },
          {
            type: "tool",
            state: "waiting",
            name: "private-tool",
            call: "tool-id",
            title: "private-title",
            input: "private-input",
            output: "private-output",
          },
          { type: "card", kind: "approval", id: "private-approval" },
          { type: "question", id: "qst_open", text: "How many tables?", options: ["Two", "Three"] },
          {
            type: "question",
            id: "qst_multi",
            text: "Which days?",
            multiple: true,
            options: ["Monday", "Tuesday", "Friday"],
            answer: "Monday, Friday, after noon",
            answered_by: person,
          },
          { type: "question", id: "qst_typed", text: "Which room?", answer: "Room five", answered_by: owner },
          {
            type: "question",
            id: "qst_closed",
            text: "Book the hall?",
            options: ["Yes", "No"],
            gone: "The hall was closed.",
            answer: "private-stale-answer",
            answered_by: person,
          },
          {
            type: "question",
            id: "qst_legacy",
            text: "Confirm the arrival time",
            answer: "private-unattributed-answer",
          },
          {
            type: "question",
            id: "lfr_private",
            text: "private-filename",
            answer: "private-file-answer",
            answered_by: owner,
          },
          {
            type: "plan",
            steps: [
              { state: "done", text: "Open the workshop" },
              { state: "active", text: "Set out name tags" },
            ],
          },
        ],
        { sender: agent, pinned: true, provenance: { provider: "Fixture AI", model: "Model 1" } },
      ),
      message(5, [{ type: "thinking", text: "private-message" }], { sender: agent }),
    ];
    const markdown =
      recordTitle(chat.title) +
      rows
        .map((m) => {
          const section = recordSection(m, names, replySource(m));
          return section ? section.heading + section.body : "";
        })
        .join("");
    expect(markdown).not.toMatch(/private-|hidden-|Wrong agent/);
    expect(markdown).toMatchInlineSnapshot(`
      "# Workshop \\# planning

      ## Workspace owner · 2026-12-05 14:01 UTC

      ~~~
      Ask the workshop team.
      ~~~

      ## Noor · 2026-12-05 14:02 UTC · Team post

      ~~~
      I can open the room.
      ~~~

      ## Noor · 2026-12-05 14:03 UTC · Team post

      **Attachments**

      - \`\`floor\`[plan].pdf\`\`

      ## Sana · 2026-12-05 14:04 UTC · Fixture AI · Model 1 · Pinned

      ~~~
      Seats are ready.
      ![tracking](https://fixture.invalid/image)
      All set.
      ~~~

      **Waiting for an answer**

      ~~~
      How many tables?
      ~~~

      - [ ] A. Two
      - [ ] B. Three

      **Answered by Noor**

      ~~~
      Which days?
      ~~~

      - [x] A. Monday
      - [ ] B. Tuesday
      - [x] C. Friday

      ~~~
      after noon
      ~~~

      **Answered by Workspace owner**

      ~~~
      Which room?
      ~~~

      ~~~
      Room five
      ~~~

      **Question closed**

      ~~~
      Book the hall?
      ~~~

      - [ ] A. Yes
      - [ ] B. No

      ~~~
      The hall was closed.
      ~~~

      **Question answered**

      ~~~
      Confirm the arrival time
      ~~~

      - [x] Open the workshop
      - [ ] Set out name tags

      "
    `);
  });

  it("localizes the surrounding record and keeps a whole Unicode filename", () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    const row = message(
      1,
      [
        { type: "question", id: "qst_open", text: "कौन-सा हॉल?" },
        { type: "file", ...attachment, name: "../../नक्शा.pdf" },
      ],
      { pinned: true },
    );
    const section = recordSection(row, names, "")!;
    expect(section.heading).toContain("वर्कस्पेस का मालिक · 2026-12-05 14:01 UTC · पिन किया हुआ");
    expect(section.body).toContain("**जवाब का इंतज़ार है**");
    expect(section.body).toContain("**संलग्न फ़ाइलें**\n\n- `नक्शा.pdf`");
    expect(recordFilename("कारखाना योजना")).toBe("कारखाना योजना.md");
    expect(recordFilename(`a${"𠀀".repeat(80)}`)).toBe(`a${"𠀀".repeat(59)}.md`);
  });

  it("attributes posted suggestions to the agent and room digests to their named source", () => {
    const suggestion = message(
      1,
      [{ type: "automated_update", sender_name: "Follow-up suggestion", text: "Check the timetable." }],
      { sender: agent },
    );
    const digest = message(
      2,
      [{ type: "room_digest", sender_name: "Weekly check", count: 3, count_unread: false }],
      { sender: { kind: "chausar" } },
    );
    expect(recordSection(suggestion, names, "")?.heading).toContain(
      "## Sana · 2026-12-05 14:01 UTC · Follow-up suggestion",
    );
    expect(recordSection(digest, names, "")).toMatchObject({
      heading: "## Weekly check · 2026-12-05 14:02 UTC\n\n",
      body: "_Room digest · 3 updates_\n\n",
    });
  });

  it("reads every page in chronological order and includes a reply to a parent on an older page", async () => {
    const capture = captureDownload();
    const signal = new AbortController().signal;
    const rows = Array.from({ length: 200 }, (_, i) =>
      message(i + 1, [{ type: "text", text: `Line ${i + 1}.` }]),
    );
    rows[199] = message(200, [{ type: "team_post", text: "", attachments: [attachment] }], {
      sender: person,
      reply_to: "m1",
    });
    const newest = message(201, [{ type: "text", text: "New after starting" }]);
    const call = vi.fn(async (op, input: { before?: string; limit: number }) => {
      if (op === "conversations.get") return chat;
      if (input.limit === 1) return [newest];
      return rows
        .filter((m) => m.seq < (input.before ? Number(input.before.slice(1)) : Infinity))
        .slice(-100)
        .reverse();
    });
    await downloadChat(chat, call as unknown as ReturnType<typeof useCall>, names, signal);
    expect(call.mock.calls.map(([op, input]) => [op, input.before, input.limit])).toEqual([
      ["messages.list", undefined, 100],
      ["messages.list", "m101", 100],
      ["messages.list", "m1", 100],
      ["conversations.get", undefined, undefined],
      ["messages.list", undefined, 1],
    ]);
    expect(capture.link.click).toHaveBeenCalledOnce();
    expect(capture.link.download).toBe("Workshop planning.md");
    const markdown = await capture.text();
    expect(markdown.match(/^Line \d+\.$/gm)).toEqual(Array.from({ length: 199 }, (_, i) => `Line ${i + 1}.`));
    expect(markdown).toContain("_Reply to Workspace owner · 2026-12-05 14:01 UTC_");
    expect(markdown).toContain("- ``floor`[plan].pdf``");
    expect(markdown).not.toContain("New after starting");
    expect(capture.revoke).not.toHaveBeenCalled();
    vi.runOnlyPendingTimers();
    expect(capture.revoke).toHaveBeenCalledWith("blob:fixture");
  });

  it.each(["aborted", "revoked", "agent grant narrowed", "wrong workspace", "stalled cursor"])(
    "never creates a download when the read is %s",
    async (failure) => {
      const { create, link } = captureDownload();
      const controller = new AbortController();
      const rows = Array.from({ length: 100 }, (_, i) =>
        message(100 - i, [{ type: "text", text: "Buffered" }]),
      );
      const call = vi.fn(async (op, input: { before?: string; limit?: number }, signal: AbortSignal) => {
        expect(signal).toBe(controller.signal);
        if (op === "conversations.get")
          return failure === "agent grant narrowed" ? { ...chat, agent_access: "view" } : chat;
        if (input.limit === 1) throw new EngineError({ code: "denied", message: "Read revoked" });
        if (!input.before) return rows;
        if (failure === "aborted") controller.abort();
        if (failure === "wrong workspace") return [{ ...rows[0], workspace_id: "other", seq: 0 }];
        return failure === "stalled cursor" || failure === "aborted" ? rows : [];
      });
      await expect(
        downloadChat(chat, call as unknown as ReturnType<typeof useCall>, names, controller.signal),
      ).rejects.toMatchObject(
        failure === "aborted"
          ? { name: "AbortError" }
          : { code: failure === "revoked" || failure === "agent grant narrowed" ? "denied" : "conflict" },
      );
      expect(create).not.toHaveBeenCalled();
      expect(link.click).not.toHaveBeenCalled();
    },
  );
});
