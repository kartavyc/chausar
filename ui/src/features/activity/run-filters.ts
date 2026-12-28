import type { RunState, RunsList } from "@/contracts";

export type RunFilters = { agent: string; state: RunState | "all"; from: string; to: string };
export const emptyFilters: RunFilters = { agent: "all", state: "all", from: "", to: "" };

export const runPageSize = 25;

type RunHistoryInput = RunsList & { updated_from?: number; updated_before?: number };

/** ISO dates are calendar labels. Advance the label before converting it to local time. */
function midnight(day: string, next = false): number {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day) || day.startsWith("0000")) return NaN;
  const calendar = new Date(`${day}T00:00:00Z`);
  if (!Number.isFinite(+calendar) || !calendar.toISOString().startsWith(day)) return NaN;
  if (next) calendar.setUTCDate(calendar.getUTCDate() + 1);
  return Date.parse(calendar.toISOString().slice(0, -1));
}

export function historyInput(filters: RunFilters): RunHistoryInput | undefined {
  const from = filters.from ? midnight(filters.from) : undefined;
  const before = filters.to ? midnight(filters.to, true) : undefined;
  if (Number.isNaN(from) || Number.isNaN(before) || (filters.from && filters.to && filters.from > filters.to))
    return undefined;
  return {
    agent_id: filters.agent === "all" ? undefined : filters.agent,
    state: filters.state === "all" ? undefined : filters.state,
    updated_from: from,
    updated_before: before,
    limit: runPageSize + 1,
  };
}
