/** Local preview only. Never interpret text as commands or copy provider metadata into a turn. */
export type History = {
  source: "codex" | "claude" | "chatgpt" | "grok";
  title: string;
  turns: { speaker: "human" | "assistant"; text: string }[];
  skipped: number;
};

type Row = Record<string, unknown>;
type Speaker = History["turns"][number]["speaker"];
type Budget = { rows: number; turns: number; bytes: number };
const encoder = new TextEncoder();
const maxFile = 16 * 1024 * 1024;
const maxTurn = 64 * 1024;

function object(value: unknown): value is Row {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function speaker(role: unknown) {
  return role === "user" ? "human" : role === "assistant" ? "assistant" : null;
}

// Match the engine's redaction rules before preview. The engine separately checks each choice.
const secrets = [
  /PRIVATE KEY-----|\b(?:bearer|basic)\s+[a-z0-9._~+/=-]{8,}/i,
  /(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key)["']?\s*[:=]\s*["']?[^\s"',}&]+/i,
  /--?(?:[a-z]{1,48}-){0,10}(?:token|secret|password|passwd|pwd|api-?key)\s+[^\s-]/i,
  /[?&](?:token|key|code|sig|signature|access_token|auth)=[^&\s]+/i,
  /\b(?:sk|pk|rk|ghp|gho|ghs|xox[abp]|AKIA)[-_A-Za-z0-9]{12,}|\b[A-Fa-f0-9]{48,}\b/,
  /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+/,
  /\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|ASIA|ya29\.)[A-Za-z0-9_-]{10,}/,
  /\b(?:password|passcode|api[ _-]?key|access[ _-]?token)\s+is\s+\S+/i,
  /:\/\/[^/\s:]+:[^/\s@]+@/,
];

// Reject machine context even when a recorder presented it as a user message. Do not extract
// "instructions" from around the markers. Ordinary markup remains plain text for review.
const wrappers = [
  /<\/?(?:(?:system|developer|assistant|user|agent|subagent)(?:_message)?|tool|function|function_calls|tool[-_](?:call|result|response))(?:[\s>/]|$)/i,
  /<\/?(?:environment_context|external_context|turn_aborted|permissions|(?:user_|skills_)?instructions|collaboration_mode|context|skill|multi_agent_role|app-context)(?:[\s>/]|$)/i,
  /<\/?(?:subagent_notification|agent_notification|task[-_]notification|teammate-message|system-reminder|ide_opened_file|ide_selection|ide_diagnostics)(?:[\s>/]|$)/i,
  /<\/?(?:(?:local-)?command(?:[-_][^>\s]*)?|bash-(?:input|stdout|stderr)|response-annotations|send_user_message_question_reply)(?:[\s>/]|$)/i,
  /<\|(?:im_start|im_end|start_header_id|system|user|assistant|developer)\|>|<<\/?SYS>>|\[\/?INST\]/i,
  /^# (?:AGENTS\.md instructions|Files mentioned by the user:|Context from my IDE|Response annotations:)/im,
  /^Caveat: The messages below were generated|^This session is being continued from a previous conversation/im,
  /^\[(?:Request interrupted|(?:system|developer|assistant|tool)\])/im,
];

function safe(text: string): boolean {
  return (
    !!text &&
    text.length <= maxTurn &&
    encoder.encode(text).length <= maxTurn &&
    !text.includes("\0") &&
    !/[\u202A-\u202E\u2066-\u2069]/u.test(text) &&
    !/[\uD800-\uDFFF]/u.test(text) &&
    !wrappers.some((pattern) => pattern.test(text)) &&
    !secrets.some((pattern) => pattern.test(text))
  );
}

function ignored(row: Row) {
  return Boolean(
    row.isSidechain ||
    row.isMeta ||
    row.isCompactSummary ||
    row.isApiErrorMessage ||
    row.isVirtual ||
    row.isSynthetic ||
    row.isHidden ||
    row.is_hidden ||
    row.isDeleted ||
    row.isToolResult ||
    row.is_error ||
    row.hidden ||
    row.deleted ||
    row.is_deleted ||
    row.deleted_at ||
    row.is_visually_hidden_from_conversation ||
    row.is_user_system_message ||
    row.is_visible === false ||
    row.isVisible === false ||
    row.toolUseResult ||
    row.sourceToolAssistantUUID ||
    row.channel === "analysis" ||
    row.status === "deleted" ||
    row.status === "failed" ||
    (row.recipient && row.recipient !== "all"),
  );
}

function hidden(row: Row) {
  return ignored(row) || (object(row.metadata) && ignored(row.metadata));
}

function empty(source: History["source"]): History {
  return { source, title: "", turns: [], skipped: 0 };
}

function finish(h: History, rawTitle?: unknown): History[] {
  if (!h.turns.length) return [];
  // A title inferred from the first message would disclose it even when it is
  // unchecked. Leave the title empty for the UI's neutral, translated default.
  if (typeof rawTitle === "string" && safe(rawTitle.trim())) {
    const title = rawTitle.trim().replace(/\s+/g, " ");
    if (title.length <= 120 && safe(title)) h.title = title;
  }
  return [h];
}

function append(h: History, who: Speaker, raw: string, budget: Budget) {
  const text = raw.trim();
  if (!safe(text)) {
    h.skipped++;
    return;
  }
  budget.bytes += encoder.encode(text).length;
  budget.turns++;
  h.turns.push({ speaker: who, text });
}

function content(value: unknown, type: string): string {
  if (typeof value === "string") return value;
  if (!Array.isArray(value)) return "";
  const parts: string[] = [];
  for (const part of value) {
    if (!object(part)) continue;
    if (part.type === "tool_result") return "";
    if ((part.type === type || part.type === "text") && typeof part.text === "string" && !hidden(part))
      parts.push(part.text);
  }
  return parts.join("\n");
}

// Prefer response_item per turn and speaker. Event mirrors are not another conversation.
// Keep array order and never deduplicate by words — a user can ask the same thing twice.
function codex(rows: Row[], budget: Budget) {
  const h = empty("codex");
  const canonical = new Set<string>();
  const represented = new Set<Speaker>();
  const lines: { key: string; who: Speaker; event: boolean; text: string }[] = [];
  let turn = "";
  for (const r of rows) {
    if (!object(r.payload)) continue;
    const p = r.payload;
    if (r.type === "session_meta" && (p.source === "subagent" || (object(p.source) && p.source.subagent)))
      return [];
    if (r.type === "turn_context" || (r.type === "event_msg" && p.type === "task_started")) {
      if (typeof p.turn_id === "string" && p.turn_id.length <= 256) turn = p.turn_id;
      continue;
    }
    const event = r.type === "event_msg";
    const who = event
      ? p.type === "user_message"
        ? "human"
        : p.type === "agent_message"
          ? "assistant"
          : null
      : r.type === "response_item" && p.type === "message"
        ? speaker(p.role)
        : null;
    if (!who) {
      if (p.type === "message") h.skipped++;
      continue;
    }
    const id = typeof p.turn_id === "string" && p.turn_id.length <= 256 ? p.turn_id : turn;
    const key = who + "/" + id;
    if (!event) {
      represented.add(who);
      canonical.add(key);
    }
    const text =
      hidden(p) || hidden(r)
        ? ""
        : event
          ? typeof p.message === "string"
            ? p.message
            : ""
          : content(p.content, who === "human" ? "input_text" : "output_text");
    lines.push({ key, who, event, text });
  }
  for (const l of lines) {
    // Older files can omit turn IDs on either side of a mirror. In that case use
    // only the canonical representation of this speaker throughout the session.
    if (
      l.event &&
      represented.has(l.who) &&
      (canonical.has(l.key) || canonical.has(l.who + "/") || l.key.endsWith("/"))
    )
      continue;
    append(h, l.who, l.text, budget);
  }
  return finish(h);
}

function claude(rows: Row[], budget: Budget) {
  const h = empty("claude");
  // A provider can stream several records for one assistant message. Merge only when
  // the same explicit message ID is present, never adjacent messages just by speaker.
  const fragments: { who: Speaker; words: string[]; invalid: boolean }[] = [];
  const ids = new Map<string, number>();
  for (const row of rows) {
    const who = speaker(row.type);
    if (!who) continue;
    if (
      !object(row.message) ||
      row.message.role !== row.type ||
      hidden(row) ||
      hidden(row.message) ||
      row.agentId
    ) {
      h.skipped++;
      continue;
    }
    const m = row.message;
    const rawId = m.id ?? row.uuid;
    const key = typeof rawId === "string" && rawId && rawId.length <= 256 ? who + "/" + rawId : "";
    const words = content(m.content, "text");
    if (!words.trim()) {
      h.skipped++;
      continue;
    }
    const i = key ? ids.get(key) : undefined;
    if (i === undefined) {
      if (key) ids.set(key, fragments.length);
      fragments.push({ who, words: [words], invalid: !safe(words.trim()) });
    } else {
      const f = fragments[i]!;
      const last = f.words.at(-1)!;
      if (!safe(words.trim())) f.invalid = true;
      if (words.startsWith(last)) f.words[f.words.length - 1] = words;
      else if (!last.startsWith(words)) f.words.push(words);
    }
  }
  for (const f of fragments) append(h, f.who, f.invalid ? "" : f.words.join("\n"), budget);
  return finish(h);
}

// Grok returns history as ACP session/update notifications during session/load.
// Replay files share that protocol with other apps, so the person chooses Grok.
function grok(rows: unknown[], budget: Budget) {
  if (rows.length > 50_000) return [];
  const h = empty("grok");
  const completed = new Set<string>();
  let session: string | undefined;
  let output = false;
  let message: { who: Speaker; key: string; chunks: string[]; length: number; excluded: boolean } | undefined;
  const finishMessage = () => {
    if (!message) return;
    if (message.key && completed.has(message.key)) return;
    if (message.key) completed.add(message.key);
    const text = message.excluded ? "" : message.chunks.join("");
    // OpenBot can supply its own private context as part of a replayed user prompt.
    append(h, message.who, /<\/?openbot[-_][\w-]+(?:[\s>/]|$)/i.test(text) ? "" : text, budget);
  };
  for (const row of rows) {
    if (!object(row) || row.jsonrpc !== "2.0") return [];
    if (row.method !== "session/update" && row.method !== "session/load") continue;
    const p = row.params;
    if (!object(p) || typeof p.sessionId !== "string" || !p.sessionId || p.sessionId.length > 256) return [];
    if (session !== undefined && (session !== p.sessionId || row.method === "session/load")) return [];
    session = p.sessionId;
    if (row.method === "session/load") {
      if (!Object.hasOwn(row, "id")) return [];
      continue;
    }
    if (Object.hasOwn(row, "id") || !object(p.update)) return [];
    const u = p.update;
    const c = u.content;
    const kind = u.sessionUpdate;
    const who = kind === "user_message_chunk" ? "human" : kind === "agent_message_chunk" ? "assistant" : null;
    if (kind === "agent_thought_chunk" || kind === "tool_call" || kind === "tool_call_update") output = true;
    if (!who || !object(c) || c.type !== "text" || typeof c.text !== "string") {
      h.skipped++;
      continue;
    }
    const id = u.messageId;
    if (id !== undefined && (typeof id !== "string" || !id || id.length > 256)) return [];
    const key = id === undefined ? "" : who + "/" + id;
    if (
      !message ||
      message.who !== who ||
      (key && message.key && key !== message.key) ||
      (who === "human" && output)
    ) {
      finishMessage();
      message = { who, key, chunks: [], length: 0, excluded: false };
    } else if (key) {
      message.key = key;
    }
    output = who === "assistant";
    const audience = object(c.annotations) ? c.annotations.audience : undefined;
    message.length += c.text.length;
    if (
      message.length > maxTurn ||
      [row, p, u, c].some((v) => hidden(v) || (object(v._meta) && hidden(v._meta))) ||
      (audience !== undefined && (!Array.isArray(audience) || !audience.includes("user")))
    ) {
      message.excluded = true;
      message.chunks = [];
    }
    // Adjacent chunks with one message ID are deltas. Identical words may be deliberate.
    if (!message.excluded) message.chunks.push(c.text);
  }
  finishMessage();
  return finish(h);
}

function chatgpt(value: unknown, budget: Budget): History[] {
  const items = Array.isArray(value)
    ? value
    : object(value) && Array.isArray(value.conversations)
      ? value.conversations
      : [value];
  if (items.length > 1000) return [];
  const result: History[] = [];
  for (const item of items) {
    if (!object(item)) return [];
    if (hidden(item)) continue;
    if (!object(item.mapping) || typeof item.current_node !== "string") return [];
    const map = item.mapping;
    budget.rows += Object.keys(map).length;
    if (budget.rows > 50_000) return [];
    const path: Row[] = [];
    let id: unknown = item.current_node;
    const seen = new Set<string>();
    while (id !== null) {
      if (typeof id !== "string" || !id || seen.has(id) || !Object.hasOwn(map, id)) return [];
      const node: unknown = map[id];
      if (!object(node) || (node.id !== undefined && node.id !== id)) return [];
      seen.add(id);
      path.push(node);
      id = node.parent;
    }
    const h = empty("chatgpt");
    for (const node of path.reverse()) {
      const m = node.message;
      if (m == null) continue;
      if (!object(m)) return [];
      const who = object(m.author) ? speaker(m.author.role) : null;
      const c = m.content;
      if (
        hidden(node) ||
        hidden(m) ||
        !who ||
        !object(c) ||
        (c.content_type !== "text" && c.content_type !== "multimodal_text") ||
        !Array.isArray(c.parts)
      ) {
        h.skipped++;
        continue;
      }
      append(h, who, c.parts.filter((p) => typeof p === "string").join("\n"), budget);
    }
    result.push(...finish(h, item.title));
  }
  return result;
}

// Check the shape before JSON.parse can allocate millions of tiny objects from
// a small-looking file. Quoted brackets and escaped quotes are plain content.
function bounded(text: string) {
  let quoted = false;
  let depth = 0;
  let containers = 0;
  let separators = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quoted && ch === "\\") i++;
    else if (ch === '"') quoted = !quoted;
    else if (!quoted) {
      if (ch === "[" || ch === "{") {
        if (++depth > 96 || ++containers > 300_000) return false;
      } else if (ch === "]" || ch === "}") {
        if (--depth < 0) return false;
      } else if (ch === "," && ++separators > 1_000_000) return false;
    }
  }
  return !quoted && depth === 0;
}

export function readHistory(filename: string, text: string, format: "auto" | "grok" = "auto"): History[] {
  try {
    if (
      !/\.(?:jsonl?|ndjson)$/i.test(filename) ||
      text.length > maxFile ||
      encoder.encode(text).length > maxFile
    )
      return [];
    const body = text.trim();
    if (!body || body.includes("\0") || !bounded(body)) return [];
    const budget = { rows: 0, turns: 0, bytes: 0 };
    let result: History[];
    if (/\.json$/i.test(filename)) {
      const value: unknown = JSON.parse(body);
      result =
        format === "grok" ? grok(Array.isArray(value) ? value : [value], budget) : chatgpt(value, budget);
    } else {
      const rows: Row[] = [];
      let source: History["source"] | undefined;
      let start = 0;
      while (start < body.length) {
        const next = body.indexOf("\n", start);
        const line = body.slice(start, next === -1 ? undefined : next).trim();
        start = next === -1 ? body.length : next + 1;
        if (!line) continue;
        if (++budget.rows > 50_000) return [];
        const row: unknown = JSON.parse(line);
        if (!object(row) || (format === "auto" && typeof row.type !== "string")) return [];
        if (
          format === "auto" &&
          (row.type === "response_item" ||
            row.type === "event_msg" ||
            row.type === "assistant" ||
            row.type === "user")
        ) {
          const kind = speaker(row.type) ? "claude" : "codex";
          if (source && source !== kind) return [];
          source = kind;
        }
        rows.push(row);
      }
      result =
        format === "grok"
          ? grok(rows, budget)
          : source === "codex"
            ? codex(rows, budget)
            : source === "claude"
              ? claude(rows, budget)
              : [];
    }
    return budget.turns > 10_000 || budget.bytes > 4 * 1024 * 1024 ? [] : result;
  } catch {
    return [];
  }
}
