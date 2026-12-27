// File is the capability. Never ask the engine for a path or upload the source.
const bytes = 256 * 1024;
type Row = Record<string, unknown>;

function record(v: unknown): v is Row {
  return !!v && typeof v === "object" && !Array.isArray(v);
}

function words(v: unknown): string {
  if (typeof v === "string") return v;
  if (!Array.isArray(v)) return "";
  return v
    .slice(0, 8)
    .flatMap((part) => {
      if (typeof part === "string") return [part];
      return record(part) &&
        (part.type === undefined || part.type === "text" || part.type === "input_text") &&
        typeof part.text === "string"
        ? [part.text]
        : [];
    })
    .join(" ");
}

function request(row: Row, index: boolean): string {
  if (row.role !== undefined && row.role !== "user") return "";
  if (row.isMeta || row.isSidechain || row.isCompactSummary || row.toolUseResult) return "";
  if (index && row.type === undefined) {
    // Codex and Claude Code history indexes have no role. Require their distinctive fields.
    if (typeof row.session_id === "string" && typeof row.ts === "number" && typeof row.text === "string")
      return row.text;
    if (
      typeof row.project === "string" &&
      typeof row.timestamp === "number" &&
      typeof row.display === "string"
    )
      return row.display;
  }
  const p = row.payload;
  if (record(p) && (p.role === undefined || p.role === "user")) {
    if (row.type === "event_msg" && p.type === "user_message" && typeof p.message === "string")
      return p.message;
    if (row.type === "response_item" && p.type === "message" && p.role === "user") return words(p.content);
  }
  if (row.type === "user") {
    if (record(row.message)) return row.message.role === "user" ? words(row.message.content) : "";
    return words(row.content);
  }
  if (row.type === "USER_INPUT" && row.source === "USER_EXPLICIT" && typeof row.content === "string")
    return /<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/.exec(row.content)?.[1] ?? "";
  return "";
}

function parse(s: string): unknown {
  try {
    return JSON.parse(s);
  } catch {
    return null;
  }
}

export async function sample(file: File): Promise<string[]> {
  const json = /\.json$/i.test(file.name);
  if (json && file.size > bytes) return [];
  if (!json && !/\.jsonl$/i.test(file.name)) return [];
  const text = await file.slice(-bytes).text();
  let rows: unknown[];
  if (json) {
    const session = parse(text);
    if (!record(session) || !Array.isArray(session.messages)) return [];
    rows = session.messages.slice(-256);
  } else {
    const lines = text.split("\n");
    if (file.size > bytes) lines.shift(); // A partial first record is never a request.
    rows = lines.slice(-256).map(parse);
  }
  const result: string[] = [];
  const seen = new Set<string>();
  for (const row of rows.reverse()) {
    if (!record(row)) continue;
    const s = request(row, file.name === "history.jsonl")
      .trim()
      .replace(/\s+/gu, " ");
    if (
      !s ||
      /^(?:# AGENTS\.md|<environment_context>|<system|<local-command|<command-|\[Request interrupted)/i.test(
        s,
      )
    )
      continue;
    if (
      /private key-----|\b(?:bearer|password|passwd|token|api[ _-]?key|secret|authorization|cookie)\b|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[\w-]{10,}|[\p{Cc}\u061c\u200b\u200e\u200f\u202a-\u202e\u2060-\u2069]/iu.test(
        s,
      )
    )
      continue;
    const snippet = [...s].slice(0, 400).join("").trim();
    if (seen.has(snippet.toLowerCase())) continue;
    seen.add(snippet.toLowerCase());
    result.push(snippet);
    if (result.length === 10) break;
  }
  return result;
}
