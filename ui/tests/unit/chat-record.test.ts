import { afterEach, describe, expect, it, vi } from "vitest";
import { EngineError, type Message, type Part, type useCall } from "@/engine";
import { downloadChat, recordFilename, replyLabels, replySource } from "@/features/chat/record";
import { messageAuthor } from "@/features/chat/message-author";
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

it("identifies the recorded account even when another login has the same model", () => {
  const reply = message(1, [], {
    sender: agent,
    provenance: { provider: "codex_original", model: "ink" },
  });
  const selected = { id: "codex_selected", name: "Codex · Press" };
  const original = { id: "codex_original", name: "Codex · Studio" };
  expect(replySource(reply, replyLabels([selected, original]))).toBe("Codex · Studio · ink");
  expect(replySource(reply, replyLabels([selected]))).toBe("ink");
  expect(replySource(reply, replyLabels([{ ...original, name: original.id }]))).toBe("ink");
});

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
  it("records validated interactive forms and tables without control values or hidden data", () => {
    const form = {
      title: "Event details",
      fields: [
        { id: "contact", label: "Guest", kind: "text", value: "private-default" },
        { id: "day", label: "Day", kind: "select", options: ["Monday", "Friday"] },
      ],
    };
    const table = {
      title: "Attendance",
      columns: [
        { key: "day", label: "Day" },
        { key: "count", label: "Count", numeric: true },
      ],
      rows: [
        { day: "Monday", count: 12 },
        { day: "/private/file_123", count: 8 },
      ],
    };
    const body = recordSection(
      message(
        1,
        [
          {
            type: "text",
            text: `Before\n\`\`\`form\n${JSON.stringify(form)}\n\`\`\`\n\`\`\`table\n${JSON.stringify(table)}\n\`\`\`\nAfter`,
          },
        ],
        { sender: agent },
      ),
      names,
      "",
    )!.body;
    expect(body).toContain("Form · Event details\n- Guest\n- Day\n  - Monday\n  - Friday");
    expect(body).toContain("Table · Attendance\nDay | Count\nMonday | 12\n– | 8");
    expect(body).not.toMatch(/private|file_123|contact|"rows"/);
    prefs.set((p) => ({ ...p, language: "hi" }));
    const hindi = recordSection(
      message(2, [{ type: "text", text: `~~~form\n${JSON.stringify(form)}\n~~~` }], { sender: agent }),
      names,
      "",
    )!.body;
    expect(hindi).toContain("फ़ॉर्म · Event details");
  });

  it("omits malformed and unfinished card payloads", () => {
    const text =
      'Before\n```table\n{"title":"private-hidden","columns":[]}\n```\nAfter\n```form\nprivate-unclosed';
    const body = recordSection(message(1, [{ type: "text", text }], { sender: agent }), names, "")!.body;
    expect(body).toContain("Before\nCard content omitted\nAfter\nCard content omitted");
    expect(body).not.toContain("private");
  });

  it("records inert view text and selected data without control inputs, hidden columns or file ids", () => {
    const press = { op: "hidden.operation", input: { email: "hidden@example.test" } };
    const view: Part = {
      type: "view",
      spec: {
        type: "stack",
        items: [
          { type: "text", text: "Week one\n~~~\n<img src='test'>" },
          { type: "text", text: "https://fixture.invalid/?signature=hidden" },
          { type: "stat", label: "Guests", value: "24", delta: "+2" },
          {
            type: "row",
            items: [
              { type: "badge", label: "Open" },
              { type: "image", file_id: "hidden-image", alt: "Floor plan" },
              { type: "progress", label: "Prepared", value: 3, max: 4 },
            ],
          },
          {
            type: "table",
            columns: [
              { key: "n", label: "Count" },
              { key: "a", label: "Area" },
            ],
            rows: [
              { n: 6, a: "West", other: "hidden-other" },
              { n: { value: "hidden-nested" }, a: "East" },
            ],
          },
          {
            type: "chart",
            kind: "line",
            x: "hidden-axis",
            series: [{ key: "hidden-key", label: "Attendance" }],
            data: [
              { "hidden-axis": "Monday", "hidden-key": 14, extra: "hidden-extra" },
              { "hidden-axis": "Tuesday", "hidden-key": "hidden-invalid" },
            ],
          },
          { type: "list", ordered: true, items: [{ title: "Seats", text: "Booked", press }] },
          { type: "button", label: "Show more", press },
          {
            type: "form",
            label: "Save details",
            fields: [
              { name: "contact", label: "Name", kind: "text", value: "hidden-value", hint: "As on badge" },
              {
                name: "hidden-day",
                label: "Day",
                kind: "select",
                options: ["Monday", "Friday"],
                value: "Monday",
              },
            ],
            submit: press,
          },
        ],
      },
    };
    const item = message(2, [view, { type: "card", kind: "receipt", id: "hidden-receipt" }], {
      sender: agent,
    });
    const body = recordSection(item, names, "")!.body;
    expect(body).toContain("~~~~\nWeek one\n~~~\n<img src='test'>\n–");
    expect(body).toContain("Guests · 24 · +2\nOpen\nImage · Floor plan\nPrepared · 75%");
    expect(body).toContain("Count | Area\n6 | West\n– | East");
    expect(body).toContain("Chart | Attendance\nMonday | 14\nTuesday | –");
    expect(body).toContain(
      "1. Seats · Booked\nButton · Show more\nForm · Save details\n- Name\n  As on badge\n- Day\n  - Monday\n  - Friday\n~~~~",
    );
    expect(body).toContain("_Attached card · Receipt_");
    expect(body).not.toContain("hidden");
    prefs.set((p) => ({ ...p, language: "hi" }));
    const hindi = recordSection(item, names, "")!.body;
    expect(hindi).toContain("फ़ॉर्म · Save details");
    expect(hindi).toContain("जुड़ा कार्ड · ");
    expect(hindi).not.toContain("hidden");
  });

  it("skips unknown data and stops before repeating a large cell into an incomplete row", () => {
    const data: Part = {
      type: "view",
      spec: {
        type: "table",
        columns: Array.from({ length: 64 }, () => ({ key: "x", label: "Seats" })),
        rows: [{ x: "daily" }, { x: "partial".repeat(3000) }],
      },
    };
    const body = recordSection(message(1, [data]), names, "")!.body;
    expect(body).toContain("daily | daily");
    expect(body).not.toContain("partial");
    expect(body).toContain("Only part of this view is shown.");
    expect(
      recordSection(
        message(2, [
          { type: "view", spec: { type: "unknown", text: "hidden" } } as unknown as Part,
          { type: "card", kind: "constructor", id: "hidden" } as unknown as Part,
          { type: "card", kind: "approval", id: "" },
        ]),
        names,
        "",
      )?.body,
    ).toContain("Card content omitted");
  });

  it("exports visible chart and poster data and marks unsupported previews without their payload", () => {
    const text = [
      "```bar",
      "title: Attendance",
      "Day,Guests",
      "Monday,12",
      "Tuesday,15",
      "```",
      "```poster",
      JSON.stringify([{ headline: "Open day", subline: "Visit the workshop" }]),
      "```",
      "```line",
      "title: secret token",
      "Day,Count",
      "https://fixture.invalid/?signature=hidden,2",
      "```",
      "```offer",
      '{"title":"hidden-default"}',
      "```",
      "```html",
      '<a href="https://fixture.invalid/?signature=hidden">private</a>',
      "```",
      "```products",
      "hidden-product-payload",
      "```",
    ].join("\n");
    const body = recordSection(message(1, [{ type: "text", text }], { sender: agent }), names, "")!.body;
    expect(body).toContain("Chart · Attendance\nDay | Guests\nMonday | 12\nTuesday | 15");
    expect(body).toContain("Post designs\nOpen day · Visit the workshop");
    expect(body).toContain("Chart · –\nDay | Count\n– | 2");
    expect(body.match(/Card content omitted/g)).toHaveLength(3);
    expect(body).not.toMatch(/hidden|signature|https:/);
    prefs.set((p) => ({ ...p, language: "hi" }));
    const hindi = recordSection(message(2, [{ type: "text", text }], { sender: agent }), names, "")!.body;
    expect(hindi).toContain("चार्ट · Attendance");
    expect(hindi).toContain("कार्ड की सामग्री छोड़ी गई");
  });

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
            id: "sar_private",
            text: "private-account",
            answer: "private-account-answer",
            answered_by: owner,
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
      Card content omitted
      All set.
      ~~~

      _Attached card · Request_

      _Card content omitted_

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

  it("keeps two moved namesakes distinct in the transcript, reply and download after removal", async () => {
    const capture = captureDownload();
    const earlier = message(1, [{ type: "text", text: "Original" }], {
      sender: { kind: "person", device_id: "author_firstsameSuffix" },
      historical_author: { name: "Lee", number: 1 },
    });
    const later = message(2, [{ type: "team_post", text: "Received" }], {
      sender: { kind: "person", device_id: "author_nextsameSuffix" },
      historical_author: { name: "Lee", number: 2 },
      reply_to: earlier.id,
    });
    const stale = recordNames(
      chat.workspace_id,
      [],
      [
        { device_id: "author_firstsameSuffix", name: "New assignee" },
        { device_id: "dev_current", name: "Lee" },
      ],
    );
    const removed = recordNames(chat.workspace_id, [], []);
    for (const resolve of [stale, removed]) {
      expect(messageAuthor(earlier, resolve)).toBe("Earlier writer 1 · Lee");
      expect(messageAuthor(later, resolve)).toBe("Earlier writer 2 · Lee");
      expect(recordSection(earlier, resolve, "")?.heading).toContain("## Earlier writer 1 · Lee");
    }
    const call = vi.fn(async (op) => {
      if (op === "conversations.get") return chat;
      if (op === "messages.record_revision") return { through: 2, count: 2, revision: "same" };
      if (op === "messages.list") return [later, earlier];
      throw new Error(`Unexpected operation ${op}`);
    });
    await downloadChat(
      chat,
      call as unknown as ReturnType<typeof useCall>,
      removed,
      new AbortController().signal,
    );
    const download = await capture.text();
    expect(download).toContain("## Earlier writer 1 · Lee · 2026-12-05 14:01 UTC");
    expect(download).toContain("## Earlier writer 2 · Lee · 2026-12-05 14:02 UTC · Team post");
    expect(download).toContain("_Reply to Earlier writer 1 · Lee · 2026-12-05 14:01 UTC_");
    expect(download).not.toMatch(/author_|sameSuffix|dev_current|assignee/);
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(messageAuthor(earlier, removed)).toBe("पहले लिखने वाले 1 · Lee");
    expect(recordSection(later, removed, "")?.heading).toContain("पहले लिखने वाले 2 · Lee");
  });

  it("never guesses a missing earlier name and keeps the display label inert", () => {
    const old = message(1, [{ type: "text", text: "Words" }], {
      sender: { kind: "person", device_id: "author_missing" },
    });
    const guess = vi.fn(() => "You");
    expect(messageAuthor(old, guess)).toBe("Earlier writer · name unavailable");
    expect(recordSection(old, guess, "")?.heading).toContain("## Earlier writer · name unavailable");
    expect(guess).not.toHaveBeenCalled();
    const historical_author = { name: "Lee\n# [link](x)\u202e", number: 1 };
    expect(recordSection({ ...old, historical_author }, names, "")?.heading).toBe(
      "## Earlier writer 1 · Lee \\# \\[link\\]\\(x\\) · 2026-12-05 14:01 UTC\n\n",
    );
    expect(messageAuthor({ ...old, sender: person, historical_author }, names)).toBe("Noor");
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(messageAuthor(old, guess)).toBe("पहले लिखने वाले का नाम उपलब्ध नहीं है");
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
    const call = vi.fn(async (op, input: { before?: string; limit?: number; through?: number }) => {
      if (op === "conversations.get") return chat;
      if (op === "messages.record_revision") return { through: 200, count: 200, revision: "frozen" };
      return [...rows, newest]
        .filter((m) => m.seq < (input.before ? Number(input.before.slice(1)) : Infinity))
        .slice(-100)
        .reverse();
    });
    await downloadChat(chat, call as unknown as ReturnType<typeof useCall>, names, signal);
    expect(call.mock.calls.map(([op, input]) => [op, input.before, input.limit])).toEqual([
      ["messages.record_revision", undefined, undefined],
      ["messages.list", undefined, 100],
      ["messages.list", "m102", 100],
      ["messages.list", "m2", 100],
      ["conversations.get", undefined, undefined],
      ["messages.record_revision", undefined, undefined],
    ]);
    expect(call.mock.calls.at(-1)?.[1].through).toBe(200);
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

  it("exports current passages and comments without leaking hidden cards or provider keys", async () => {
    const capture = captureDownload();
    const post = message(1, [{ type: "text", text: "Door opens at ten." }]);
    const hidden = message(2, [{ type: "text", text: "Ready.\n- ~~~TeAmMaTe\n  secret prompt\n  ~~~" }], {
      sender: agent,
      provenance: { provider: "prv_internal", model: "Test model" },
    });
    const quote = (m: Message, comment: string, revision = m.updated_at): Part => ({
      type: "message_quote",
      quote: { message_id: m.id, revision, part: 0, start: 0, end: 10, comment },
    });
    const reply = message(3, [
      quote(post, "Use this time"),
      quote(hidden, "Keep this comment"),
      quote(post, "Do not lose this", post.updated_at - 1),
    ]);
    const call = vi.fn(async (op) => {
      if (op === "conversations.get") return chat;
      if (op === "messages.record_revision") return { through: 3, count: 3, revision: "same" };
      return [reply, hidden, post];
    });
    await downloadChat(
      chat,
      call as unknown as ReturnType<typeof useCall>,
      names,
      new AbortController().signal,
      new Map([["prv_internal", "Workshop AI"]]),
    );
    const markdown = await capture.text();
    expect(markdown).toContain("Workshop AI · Test model");
    expect(markdown).not.toMatch(/prv_internal|secret prompt|teammate/i);
    expect(markdown.match(/^Door opens$/gm)).toHaveLength(1);
    expect(markdown.match(/Original passage unavailable/g)).toHaveLength(2);
    for (const comment of ["Use this time", "Keep this comment", "Do not lose this"])
      expect(markdown).toContain(comment);
  });

  it.each([
    {
      language: "en",
      flow: "Flow diagram",
      branch: "Yes · Ready? goes to Print signs",
      estimate: "Monthly estimate",
      net: "After costs",
      products: "Product comparison",
      stock: "Out of stock",
      task: "Attached card · Task",
      done: "Done",
      assignment: "First assignment",
      omitted: "Card content omitted",
    },
    {
      language: "hi",
      flow: "प्रवाह चित्र",
      branch: "Yes · Ready? से Print signs",
      estimate: "मासिक अनुमान",
      net: "खर्च के बाद",
      products: "उत्पादों की तुलना",
      stock: "स्टॉक में नहीं है",
      task: "जुड़ा कार्ड · काम",
      done: "हो गया",
      assignment: "पहला काम",
      omitted: "कार्ड की सामग्री छोड़ी गई",
    },
  ] as const)("downloads readable specialized cards in $language", async (locale) => {
    prefs.set((p) => ({ ...p, language: locale.language }));
    const capture = captureDownload();
    const signal = new AbortController().signal;
    const flow = [
      "```mermaid",
      "%% hidden-comment",
      "flowchart LR",
      "hidden-start[Inspect hall] --> hidden-choice{Ready?}",
      'hidden-choice -->|Yes| hidden-end(["Print signs"])',
      "hidden-end -- Again --> hidden-start",
      "standalone[Open doors]",
      "```",
    ].join("\n");
    const spec = {
      title: "Workshop tickets",
      currency: "INR",
      price: 100,
      cost: 30,
      fixed: 20,
      orders: 4,
      capacity: 3,
    };
    const proposal = {
      name: "Kiran",
      title: "Workshop planner",
      color: "Blue",
      instructions: "hidden-instructions",
      task: "Set out the badges.",
    };
    const products = '[{"title":"Oak sign","href":"https://fixture.invalid/?signature=hidden-link"}]';
    const row = message(
      1,
      [
        {
          type: "text",
          text:
            flow +
            `\n~~~offer\n${JSON.stringify(spec)}\n~~~\n\`\`\`teammate\n${JSON.stringify(proposal)}\n\`\`\``,
        },
        { type: "text", text: `Options\n\`\`\`products\n${products}\n\`\`\`` },
        { type: "card", kind: "task", id: "hidden-task" },
        { type: "card", kind: "task", id: "hidden-foreign-chat" },
        { type: "card", kind: "task", id: "hidden-foreign-workspace" },
        { type: "card", kind: "task", id: "hidden-denied" },
      ],
      { sender: agent },
    );
    const call = vi.fn(async (op, input, activeSignal) => {
      expect(activeSignal).toBe(signal);
      switch (op) {
        case "messages.record_revision":
          return { through: 1, count: 1, revision: "same" };
        case "messages.list":
          return [row];
        case "conversations.get":
          return chat;
        case "tasks.get": {
          if (input.id === "hidden-denied")
            throw new EngineError({ code: "denied", message: "hidden-error" });
          return {
            id: input.id,
            conversation_id: input.id === "hidden-foreign-chat" ? "other" : chat.id,
            workspace_id: input.id === "hidden-foreign-workspace" ? "other" : chat.workspace_id,
            state: "done",
            title: input.id === "hidden-task" ? "Check the doors" : "hidden-other-task",
            result: "All doors checked.",
            brief: "hidden-task-brief",
            evidence: [{ label: "hidden-evidence" }],
          };
        }
        case "messages.products":
          return [
            {
              source: { block: input.block, item: 0, version: "hidden-version" },
              title: "Oak sign",
              store: "Workshop supplies",
              price: "₹100",
              in_stock: false,
              href: "https://fixture.invalid/?signature=hidden-link",
              photo_hosts: ["hidden-host.invalid"],
            },
          ];
      }
      throw new Error(`Unexpected operation ${op}`);
    });
    await downloadChat(chat, call as unknown as ReturnType<typeof useCall>, names, signal, new Map(), {
      tasks: true,
      products: true,
    });
    expect(capture.link.click).toHaveBeenCalledOnce();
    expect(call.mock.calls.find(([op]) => op === "messages.products")?.[1]).toEqual({
      block: { conversation_id: chat.id, message_id: row.id, updated_at: row.updated_at, part: 1, line: 2 },
      text: products,
    });
    const markdown = await capture.text();
    for (const words of [
      locale.flow,
      locale.branch,
      "Open doors",
      "Inspect hall",
      "Workshop tickets",
      `${locale.estimate} · INR`,
      `${locale.net} · ₹190`,
      `${locale.assignment}\nSet out the badges.`,
      locale.products,
      "Oak sign\n  ₹100\n  Workshop supplies",
      locale.stock,
      locale.task,
      `Check the doors · ${locale.done}\nAll doors checked.`,
    ])
      expect(markdown).toContain(words);
    expect(markdown.split(locale.omitted)).toHaveLength(5);
    expect(markdown).not.toMatch(
      /hidden-|signature=|https:|```(?:mmd|mermaid|products)|flowchart LR|"currency"/,
    );
  });

  it.each([
    ["en", "Card content omitted"],
    ["hi", "कार्ड की सामग्री छोड़ी गई"],
  ] as const)("omits unsafe and malformed cards in the %s download", async (language, omission) => {
    prefs.set((p) => ({ ...p, language }));
    const capture = captureDownload();
    const text = [
      "```mmd\nflowchart TD\nA[Keep label] --> B[www.fixture.invalid?x=hidden-diagram]\n```",
      "```mermaid\nflowchart TD\nA --> B\nclick B https://fixture.invalid/hidden-click\n```",
      '~~~offer\n{"title":"hidden-bad-offer","price":{}}\n~~~',
      "```html\n<script>hidden-script</script>\n```",
      "```products\n[]\n```",
      "~~~mmd\nflowchart TD\nA[hidden-unclosed]",
    ].join("\n");
    const row = message(
      1,
      [
        { type: "text", text },
        { type: "card", kind: "task", id: "hidden-bad-task" },
        {
          type: "view",
          spec: {
            type: "form",
            label: "hidden-bad-view",
            fields: [],
            submit: { op: "hidden.operation", input: {} },
          },
        },
      ],
      { sender: agent },
    );
    const call = vi.fn(async (op, input) => {
      switch (op) {
        case "messages.record_revision":
          return { through: 1, count: 1, revision: "same" };
        case "messages.list":
          return [row];
        case "conversations.get":
          return chat;
        case "tasks.get":
          return {
            id: input.id,
            workspace_id: chat.workspace_id,
            conversation_id: chat.id,
            title: "hidden-title",
            state: "constructor",
          };
        case "messages.products":
          return [
            {
              source: { block: { ...input.block, message_id: "other" }, item: 0 },
              title: "hidden-foreign-product",
            },
          ];
      }
      throw new Error(`Unexpected operation ${op}`);
    });
    await downloadChat(
      chat,
      call as unknown as ReturnType<typeof useCall>,
      names,
      new AbortController().signal,
      new Map(),
      { tasks: true, products: true },
    );
    const markdown = await capture.text();
    expect(markdown).toContain("Keep label");
    expect(markdown.split(omission)).toHaveLength(9);
    expect(markdown).not.toMatch(/hidden-|fixture\.invalid|<script>|flowchart TD/);
  });

  it.each([
    "aborted",
    "revoked",
    "agent grant narrowed",
    "wrong workspace",
    "stalled cursor",
    "edited",
    "removed",
    "renamed",
  ])("never creates a download when the read is %s", async (failure) => {
    const { create, link } = captureDownload();
    const controller = new AbortController();
    const rows = Array.from({ length: 100 }, (_, i) =>
      message(100 - i, [{ type: "text", text: "Buffered" }]),
    );
    const call = vi.fn(async (op, input: { before?: string; through?: number }, signal: AbortSignal) => {
      expect(signal).toBe(controller.signal);
      if (op === "messages.record_revision") {
        if (input.through && failure === "revoked")
          throw new EngineError({ code: "denied", message: "Read revoked" });
        return {
          through: 100,
          count: input.through && failure === "removed" ? 99 : 100,
          revision: input.through && failure === "edited" ? "changed" : "original",
        };
      }
      if (op === "conversations.get")
        return failure === "agent grant narrowed"
          ? { ...chat, agent_access: "view" }
          : failure === "renamed"
            ? { ...chat, title: "Revised" }
            : chat;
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
  });
});
