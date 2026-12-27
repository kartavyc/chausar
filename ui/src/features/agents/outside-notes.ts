import type { McpServer, McpTool } from "@/contracts";

const record = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
const stringField = (field: unknown) => {
  const { type, anyOf } = record(field);
  return type === "string" || (Array.isArray(anyOf) && anyOf.some((v) => record(v).type === "string"));
};
export function noteSearch(server: McpServer, tool: McpTool) {
  if (tool.name !== "recall" && tool.name !== "search_memories") return null;
  const key = tool.name === "recall" ? "bank_id" : "user_id";
  const { properties, required = [] } = record(tool.input_schema);
  const props = record(properties);
  const scope = stringField(props[key]) ? key : null;
  const supported =
    stringField(props.query) &&
    Array.isArray(required) &&
    required.every((v) => v === "query" || (scope && v === scope));
  const ready = !!(
    supported &&
    server.enabled &&
    server.state === "ready" &&
    !server.asking &&
    tool.access_id &&
    tool.classified &&
    ["read", "fetch"].includes(tool.effect) &&
    tool.hint !== "destructive"
  );
  return { server, tool, scope, ready, needsScope: Array.isArray(required) && required.includes(key) };
}
export type Search = NonNullable<ReturnType<typeof noteSearch>>;

// Accept only a short list of plain strings. Never turn response-supplied
// references, links, images, ids, confidence or instructions into UI controls.
export function noteResults(output: unknown) {
  const data = record(output);
  const texts = new Set<string>();
  function read(raw: unknown, depth = 0) {
    if (depth > 6 || texts.size >= 20) return;
    if (typeof raw === "string") {
      const text = raw.trim();
      if (!text || text.length > 65536) return;
      if (text.startsWith("{") || text.startsWith("[")) {
        try {
          read(JSON.parse(text), depth + 1);
          return;
        } catch {
          return;
        }
      }
      if (text.length <= 2000) texts.add(text);
    } else if (Array.isArray(raw)) {
      for (const row of raw.slice(0, 20)) read(row, depth + 1);
    } else {
      const r = record(raw);
      const inner = r.results ?? r.memories ?? r.memory ?? r.text ?? r.data ?? r.content;
      if (inner != null) read(inner, depth + 1);
    }
  }
  read(data.structured ?? data.text);
  return [...texts];
}
