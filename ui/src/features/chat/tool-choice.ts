import type { McpServer, RequestedTool } from "@/contracts";
import { cleanText } from "@/features/agents/names";

export type ToolOption = {
  request: RequestedTool;
  server: string;
  name: string;
};

/** Retain only the chosen identity on disk. Invalid stored selections stay
 * visibly blocked instead of sending the same question without a constraint. */
export function readTool(tool?: RequestedTool): RequestedTool | undefined {
  if (tool === undefined) return;
  if (
    tool &&
    [tool.agent_id, tool.server_id, tool.access_id, tool.tool, tool.effect].every(
      (value) => typeof value === "string" && value.trim().length > 0,
    )
  ) {
    const { agent_id, server_id, access_id, tool: name, effect } = tool;
    return { agent_id, server_id, access_id, tool: name, effect };
  }
  return { agent_id: "", server_id: "", access_id: "", tool: "", effect: "send" };
}

export function sameTool(a: RequestedTool, b: RequestedTool) {
  return (
    a.agent_id === b.agent_id &&
    a.tool === b.tool &&
    a.server_id === b.server_id &&
    a.effect === b.effect &&
    a.access_id === b.access_id
  );
}

/** Both reads must agree, even when a login, grant or catalogue just changed. */
export function availableTools(
  workspace: string,
  agent: string,
  choices: RequestedTool[],
  servers: McpServer[],
): ToolOption[] {
  const available = new Map(
    choices.filter((c) => c.agent_id === agent && c.access_id && c.server_id).map((c) => [c.access_id, c]),
  );
  const out: ToolOption[] = [];
  for (const s of servers) {
    if (s.workspace_id !== workspace || !s.enabled || s.state !== "ready" || s.asking) continue;
    for (const tool of s.tools) {
      const request = tool.access_id ? available.get(tool.access_id) : undefined;
      if (
        !request ||
        request.server_id !== s.id ||
        request.tool !== tool.tool ||
        request.effect !== tool.effect
      )
        continue;
      out.push({ request, name: cleanText(tool.name) || request.tool, server: cleanText(s.title) || s.name });
    }
  }
  // Named accounts can share a display label across installations.
  const labels = new Set<string>();
  const repeated = new Set<string>();
  const key = (item: ToolOption) => (item.server + " · " + item.name).normalize("NFKC").toLowerCase();
  for (const item of out) {
    const label = key(item);
    if (labels.has(label)) repeated.add(label);
    labels.add(label);
  }
  for (const item of out)
    if (repeated.has(key(item))) item.server += " · " + item.request.server_id.slice(-6);
  return out.sort(
    (a, b) =>
      a.server.localeCompare(b.server) ||
      a.name.localeCompare(b.name) ||
      a.request.tool.localeCompare(b.request.tool),
  );
}

/** Search visible labels and the stable tool name, never the draft itself. */
export function matchingTools(options: ToolOption[], term: string) {
  const parts = term
    .toLowerCase()
    .split(/[\s.\-_]+/u)
    .filter(Boolean);
  if (!parts.length) return options;
  return options.filter((x) => {
    const haystack = [x.server, x.name, x.request.tool].join(" ").toLowerCase();
    return parts.every((q) => haystack.includes(q));
  });
}
