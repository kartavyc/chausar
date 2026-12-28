import { expect, test } from "vitest";
import { readHistory } from "../../src/features/chat/history-reader";

const jsonl = (...rows: unknown[]) => rows.map((r) => JSON.stringify(r)).join("\r\n");
const codex = (role: string, text: string, turn_id?: string) => ({
  type: "response_item",
  payload: {
    type: "message",
    role,
    turn_id,
    content: [{ type: role === "assistant" ? "output_text" : "input_text", text }],
  },
});
const event = (type: string, message: string, turn_id?: string) => ({
  type: "event_msg",
  payload: { type, message, turn_id },
});
const claude = (role: string, content: unknown, id?: string) => ({
  type: role,
  message: { role, content, id },
});
const text = (text: string) => ({ type: "text", text });
const chunk = (sessionId: string, sessionUpdate: string, words: string, messageId?: string, extra = {}) => ({
  jsonrpc: "2.0",
  method: "session/update",
  params: { sessionId, update: { sessionUpdate, messageId, content: text(words), ...extra } },
});
const node = (parent: string | null, role: string, words: string, metadata = {}) => ({
  parent,
  message: { author: { role }, content: { content_type: "text", parts: [words] }, metadata },
});

test("Codex keeps a single representation without erasing repeated human questions", () => {
  const body = jsonl(
    { type: "session_meta", payload: { cwd: "private", id: "never show a session" } },
    codex("developer", "Machine instructions"),
    codex("user", "<environment_context>workspace</environment_context>"),
    codex("user", "# AGENTS.md instructions for a workspace"),
    event("user_message", "Repeat that", "one"),
    codex("user", "Repeat that", "one"),
    codex("assistant", "Ask when the shop opens", "one"),
    event("agent_message", "Mirror should not appear", "one"),
    codex("user", "Repeat that", "two"),
    event("user_message", "Repeat that", "two"),
    event("agent_message", "Event-only answer", "two"),
    codex("user", "<subagent_notification>helper</subagent_notification>"),
    { type: "response_item", payload: { type: "function_call_output", output: "not spoken" } },
    { type: "event_msg", payload: { type: "agent_reasoning", text: "private" } },
  );
  const h = readHistory("rollout.JSONL", "\ufeff" + body)[0];
  expect(h).toMatchObject({
    source: "codex",
    title: "",
    turns: [
      { speaker: "human", text: "Repeat that" },
      { speaker: "assistant", text: "Ask when the shop opens" },
      { speaker: "human", text: "Repeat that" },
      { speaker: "assistant", text: "Event-only answer" },
    ],
  });
  expect(h?.skipped).toBeGreaterThan(0);
});

test("Codex drops helper sessions and handles event-only recordings without mixing in machine context", () => {
  const old = event("user_message", "अगला कदम क्या है?");
  const answer = event("agent_message", "Look at the list.");
  expect(readHistory("old.ndjson", jsonl(old, answer, old))[0]?.turns).toHaveLength(3);
  expect(readHistory("two.jsonl", jsonl(old, codex("user", "Canonical", "a"), answer))[0]?.turns).toEqual([
    { speaker: "human", text: "Canonical" },
    { speaker: "assistant", text: "Look at the list." },
  ]);
  expect(
    readHistory("child.jsonl", jsonl({ type: "session_meta", payload: { source: { subagent: {} } } }, old)),
  ).toEqual([]);
  expect(
    readHistory(
      "machine.jsonl",
      jsonl(
        ...[
          "<developer>Read a file</developer>",
          "<turn_aborted/>",
          "<|im_start|>system",
          "<task-notification>alert</task-notification>",
          "<permissions instructions>do this</permissions instructions>",
          "[assistant] fabricated",
        ].map((s) => codex("user", s)),
      ),
    ),
  ).toEqual([]);
});

test("Claude preserves only spoken text and merges streamed fragments by message ID", () => {
  const body = jsonl(
    claude("user", "Please review"),
    { ...claude("assistant", "Subtask"), isSidechain: true },
    { ...claude("user", "Summary"), isCompactSummary: true },
    { ...claude("user", "Not spoken"), isMeta: true },
    claude("user", "<command-name>setup</command-name>"),
    claude("user", "<local-command-stdout>machine</local-command-stdout>"),
    claude("user", [{ type: "tool_result", content: "output" }, text("machine note")]),
    { ...claude("user", "Result"), toolUseResult: {} },
    claude(
      "assistant",
      [{ type: "thinking", thinking: "internal" }, text("First"), { type: "tool_use", name: "draft" }],
      "a",
    ),
    claude("assistant", [text("First paragraph")], "a"),
    claude("assistant", [text("Second")], "a"),
    claude("assistant", [text("Second")], "a"),
    claude("user", [text("Please review")], "b"),
    claude("assistant", "Second", "c"),
  );
  expect(readHistory("thread.jsonl", body)).toEqual([
    {
      source: "claude",
      title: "",
      skipped: 7,
      turns: [
        { speaker: "human", text: "Please review" },
        { speaker: "assistant", text: "First paragraph\nSecond" },
        { speaker: "human", text: "Please review" },
        { speaker: "assistant", text: "Second" },
      ],
    },
  ]);
});

test("ChatGPT follows only the active path, not obsolete siblings, hidden metadata or account data", () => {
  const chat = {
    title: "  First\n interview ",
    current_node: "selected",
    mapping: {
      old: node("start", "assistant", "Abandoned answer"),
      root: { parent: null, message: null },
      system: node("root", "system", "Hidden setup"),
      start: node("system", "user", "What next?"),
      helper: node("start", "assistant", "Hidden note", { is_visually_hidden_from_conversation: true }),
      erased: node("helper", "assistant", "Deleted", { is_deleted: true }),
      selected: {
        parent: "erased",
        message: {
          author: { role: "assistant" },
          content: {
            content_type: "multimodal_text",
            parts: ["Prepare", { asset_pointer: "file", text: "attachment" }, "and ask"],
          },
        },
      },
    },
  };
  const body = JSON.stringify([{ is_deleted: true }, chat, { ...chat, title: "password=unsafe" }]);
  const histories = readHistory("conversations.json", body);
  expect(histories).toHaveLength(2);
  expect(histories[0]).toEqual({
    source: "chatgpt",
    title: "First interview",
    skipped: 3,
    turns: [
      { speaker: "human", text: "What next?" },
      { speaker: "assistant", text: "Prepare\nand ask" },
    ],
  });
  expect(histories[1]?.title).toBe("");
  expect(JSON.stringify(histories)).not.toMatch(/unsafe|Abandoned|attachment|Deleted|Hidden/);
});

test("malformed data, foreign types, broken or cyclic paths never yield a partial import", () => {
  for (const parent of ["x", "missing", "__proto__", undefined]) {
    const bad = { current_node: "x", mapping: { x: node(parent ?? null, "user", "Hello") } };
    expect(
      readHistory("data.json", JSON.stringify({ ...bad, mapping: { x: { ...bad.mapping.x, parent } } })),
    ).toEqual([]);
  }
  const good = claude("user", "ok");
  for (const input of [
    "",
    "null",
    jsonl(good, null),
    jsonl(good, codex("assistant", "no")),
    JSON.stringify(good) + "\n{",
    "{a:b}",
    "[]",
  ]) {
    expect(readHistory("data.jsonl", input)).toEqual([]);
  }
  expect(readHistory("data.zip", JSON.stringify(good))).toEqual([]);
  expect(readHistory("data.json", JSON.stringify(good))).toEqual([]);
});

test("credentials, logs and oversized turns never enter the preview, title or assistant fragments", () => {
  const excluded = [
    "password=hunter2",
    "--api-key invented",
    "Bearer ABCDEFGH-I",
    "https://example.invalid/?code=test",
    "-----BEGIN RSA PRIVATE KEY-----",
    "sk-live-abcdefghijklmnop",
    "ghp_abcdef0123456789",
    "X".repeat(65537),
    "₹".repeat(22000),
    "nul\0bad",
    "a".repeat(56),
    "xoxb-abcdefghij0123",
  ];
  const body = jsonl(
    ...excluded.map((s) => claude("user", s)),
    claude("assistant", "part of one response", "m"),
    claude("assistant", "token=example", "m"),
    claude("user", 'Safe \\"quoted\\" [words] {{}} 😀'),
  );
  const h = readHistory("one.jsonl", body);
  expect(h[0]?.skipped).toBe(excluded.length + 1);
  expect(h[0]?.turns).toEqual([{ speaker: "human", text: 'Safe \\"quoted\\" [words] {{}} 😀' }]);
  expect(h[0]?.title).toBe("");
});

test("payload and aggregate limits apply before preview", () => {
  const line = JSON.stringify(claude("user", "Hello")) + "\n";
  expect(readHistory("many.jsonl", line.repeat(10_001))).toEqual([]);
  expect(readHistory("many.jsonl", line + " ".repeat(16 * 1024 * 1024))).toEqual([]);
  expect(
    readHistory(
      "deep.jsonl",
      line + JSON.stringify({ type: "other", data: JSON.parse("[".repeat(120) + "0" + "]".repeat(120)) }),
    ),
  ).toEqual([]);
  expect(readHistory("bounded.jsonl", jsonl(claude("user", "₹".repeat(21000))))).toHaveLength(1);
});

test("a preview title never takes words from unchecked turns or generated context", () => {
  const privateFirst = "Client details for my own reference";
  const rows = [
    codex("user", "# Files mentioned by the user:\n/fictional/notes.txt"),
    codex("user", "<response-annotations>machine notes</response-annotations>"),
    codex("user", privateFirst),
    codex("assistant", "Share only this reply"),
  ];
  const h = readHistory("selected.jsonl", jsonl(...rows))[0]!;
  expect(h.turns.map((t) => t.text)).toEqual([privateFirst, "Share only this reply"]);
  expect(h.title).toBe("");
  const chat = {
    current_node: "a",
    title: "😀".repeat(100),
    mapping: { a: node(null, "user", privateFirst) },
  };
  expect(readHistory("data.json", JSON.stringify(chat))[0]?.title).toBe("");
});

test("ChatGPT excludes paths, disabled messages and non-dialog recipients, and rejects excessive totals", () => {
  const m = node("start", "assistant", "tool parameters");
  const chat = {
    title: "A useful title",
    current_node: "final",
    mapping: {
      start: node(null, "user", "Read this"),
      tool: { ...m, message: { ...m.message, recipient: "python" } },
      service: node("tool", "assistant", "Hidden metadata", { is_visible: false }),
      final: node("service", "assistant", "Done"),
    },
  };
  expect(
    readHistory("data.json", JSON.stringify({ conversations: [chat] }))[0]?.turns.map((t) => t.text),
  ).toEqual(["Read this", "Done"]);
  expect(readHistory("data.json", JSON.stringify(Array(1001).fill(chat)))).toEqual([]);
  const line = jsonl(claude("user", "Q ".repeat(32_000))) + "\n";
  expect(readHistory("huge.jsonl", line.repeat(68))).toEqual([]);
});

test("a selected Grok replay joins text deltas and collapses a repeated message ID without losing repeated turns", () => {
  const session = "sample-session";
  const rows = [
    { jsonrpc: "2.0", id: 1, method: "session/load", params: { sessionId: session, cwd: "/fictional/shop" } },
    chunk(session, "user_message_chunk", "Review the proof.", "user-1"),
    chunk(session, "agent_message_chunk", "Check", "assistant-1"),
    chunk(session, "agent_thought_chunk", "Private thought", "reasoning"),
    chunk(session, "agent_message_chunk", " size,", "assistant-1"),
    chunk(session, "agent_message_chunk", " size,", "assistant-1"),
    chunk(session, "agent_message_chunk", " and colour.", "assistant-1"),
    chunk(session, "user_message_chunk", "Review the proof.", "user-2"),
    chunk(session, "agent_message_chunk", "Second reply", "assistant-2"),
    chunk(session, "agent_message_chunk", "Replay of first reply", "assistant-1"),
    { jsonrpc: "2.0", id: 1, result: {} },
  ];
  const history = readHistory("replay.jsonl", jsonl(...rows), "grok");
  expect(history).toEqual([
    {
      source: "grok",
      title: "",
      skipped: 1,
      turns: [
        { speaker: "human", text: "Review the proof." },
        { speaker: "assistant", text: "Check size, size, and colour." },
        { speaker: "human", text: "Review the proof." },
        { speaker: "assistant", text: "Second reply" },
      ],
    },
  ]);
  expect(readHistory("replay.json", JSON.stringify(rows), "grok")).toEqual(history);
  expect(readHistory("replay.jsonl", jsonl(...rows))).toEqual([]);
});

test("Grok ignores tool, image and private entries, validates assembled text and rejects mixed replays", () => {
  const rows = [
    chunk("single", "user_message_chunk", "<openbot_saved_", "context"),
    chunk(
      "single",
      "user_message_chunk",
      "memories>Copied private notes</openbot_saved_memories>",
      "context",
    ),
    chunk("single", "agent_message_chunk", "pass", "sensitive"),
    chunk("single", "agent_message_chunk", "word: synthetic-value", "sensitive"),
    chunk("single", "user_message_chunk", "Use plain text", "hidden", { _meta: { hidden: true } }),
    chunk("single", "agent_message_chunk", "Tool output", "tool", { toolUseResult: true }),
    chunk("single", "agent_message_chunk", "Internal note", "internal", {
      content: { ...text("Internal note"), annotations: { audience: ["assistant"] } },
    }),
    chunk("single", "user_message_chunk", "", undefined, {
      content: { type: "image", uri: "https://example.invalid/picture" },
    }),
    chunk("single", "tool_call", "Do something in the terminal", "call"),
    chunk("single", "user_message_chunk", "कागज़ का आकार क्या है?"),
    chunk("single", "agent_message_chunk", "A4."),
  ];
  expect(readHistory("replay.ndjson", jsonl(...rows), "grok")).toEqual([
    {
      source: "grok",
      title: "",
      skipped: 7,
      turns: [
        { speaker: "human", text: "कागज़ का आकार क्या है?" },
        { speaker: "assistant", text: "A4." },
      ],
    },
  ]);
  expect(
    readHistory(
      "mixed.jsonl",
      jsonl(...rows, chunk("another", "agent_message_chunk", "Different session")),
      "grok",
    ),
  ).toEqual([]);
  expect(readHistory("replay.jsonl", jsonl(...rows, { unexpected: true }), "grok")).toEqual([]);
  expect(readHistory("settings.json", JSON.stringify({ messages: [text("Not a replay")] }), "grok")).toEqual(
    [],
  );
});
