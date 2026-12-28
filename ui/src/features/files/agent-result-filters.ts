import type { Input } from "@/engine";

export const emptyResultFilters = { query: "", agent: "", from: "", through: "" };
export type ResultFilters = typeof emptyResultFilters;

/** Convert calendar labels to local midnights. Advancing in calendar days handles clock changes. */
function midnight(day: string, following: boolean): number {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day) || day.startsWith("0000")) return NaN;
  const date = new Date(day + "T00:00:00Z");
  if (!Number.isFinite(date.getTime()) || date.toISOString().slice(0, 10) !== day) return NaN;
  if (following) date.setUTCDate(date.getUTCDate() + 1);
  return Date.parse(date.toISOString().slice(0, -1));
}

export function agentResultInput(filters: ResultFilters): Input<"files.agent_results"> | undefined {
  const from = filters.from ? midnight(filters.from, false) : undefined;
  const before = filters.through ? midnight(filters.through, true) : undefined;
  if (
    Number.isNaN(from) ||
    Number.isNaN(before) ||
    (from !== undefined && before !== undefined && from >= before)
  )
    return undefined;
  return {
    query: filters.query.trim() || undefined,
    agent_id: filters.agent || undefined,
    created_from: from,
    created_before: before,
    limit: 30,
  };
}
