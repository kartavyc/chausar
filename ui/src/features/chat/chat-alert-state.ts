export function chatAlertState(until: number | null | undefined, now = Date.now()) {
  if (until === 0) return "muted";
  return until != null && until > now ? "snoozed" : "usual";
}
