// datetime-local uses this device's zone, which can differ from the schedule's.
// Preserve the stored instant (including the second side of a DST fold) until edited.
export function localDeadline(ms: number) {
  const d = new Date(ms);
  return new Date(ms - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

export function deadlineValue(text: string, previous?: number | null) {
  if (previous != null && text === localDeadline(previous)) return previous;
  const ms = Date.parse(text);
  return Number.isFinite(ms) && localDeadline(ms) === text ? ms : undefined;
}
