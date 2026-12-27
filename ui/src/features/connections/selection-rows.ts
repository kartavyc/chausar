import type { McpChosenTool, McpServer, McpTool } from "@/contracts";

/** One line of the owner's list, by the server's own name for the tool. */
export type SelectionRow = {
  name: string;
  /** As the server lists it now. Absent when the last check did not list it. */
  tool?: McpTool;
  chosen: boolean;
  /** Chosen before, but the server now describes it differently: it is blocked until chosen again. */
  changed: boolean;
};

const same = (tool: McpTool, entry: McpChosenTool) =>
  tool.name === entry.name && (tool.definition ?? "") === entry.definition;

/** What the owner decides on: every tool listed now, then chosen ones the last check left out. */
export function selectionRows(s: McpServer): SelectionRow[] {
  const listed = [...s.tools, ...(s.withheld ?? [])].toSorted((a, b) => a.name.localeCompare(b.name));
  const entries = s.selection?.tools ?? [];
  const rows = listed.map((tool): SelectionRow => {
    const chosen = !s.selection || entries.some((entry) => same(tool, entry));
    return {
      name: tool.name,
      tool,
      chosen,
      changed: !chosen && entries.some((entry) => entry.name === tool.name),
    };
  });
  const names = new Set(listed.map((tool) => tool.name));
  const missing = [...new Set(entries.map((entry) => entry.name))].filter((name) => !names.has(name));
  return [...rows, ...missing.map((name) => ({ name, chosen: true, changed: false }))];
}

/**
 * The list to save. A tool left on keeps what was agreed before, since another account of the same
 * server may describe it differently. One that is switched off loses every entry it had.
 */
export function selectionToSave(s: McpServer, on: ReadonlySet<string>): McpChosenTool[] {
  const kept = (s.selection?.tools ?? []).filter((entry) => on.has(entry.name));
  const added = [...s.tools, ...(s.withheld ?? [])]
    .filter((tool) => on.has(tool.name) && !kept.some((entry) => same(tool, entry)))
    .map((tool) => ({ name: tool.name, definition: tool.definition ?? "" }));
  return [...kept, ...added];
}
