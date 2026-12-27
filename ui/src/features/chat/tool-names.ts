/** Only recorded identifiers, never reconstructed from a command, arguments, or a provider's prose. */
export function toolName(name: string): string | undefined {
  if (!/^[A-Za-z0-9_][A-Za-z0-9_.:-]{0,255}$/.test(name)) return;
  return name;
}

// Some providers copy the entire command (including its arguments) into the title.
export const commandStep = (name?: string) =>
  !!name &&
  /^(?:shell|powershell|bash|commandExecution|exec_command|terminals?\.(?:run|input|open))$/i.test(name);
export const helperStep = (name?: string) =>
  !!name && /^(?:helper|provider_helper|agents\.ask|subagent|agent|task)$/i.test(name);
export const privateStep = (name: string) =>
  commandStep(name) || helperStep(name) || name === "tasks.delegate" || name === "agents.message";

type Named = { name: string; state: string };
export function recentTools(calls: Named[]) {
  const active = calls.findLast((c) => c.state === "waiting") ?? calls.findLast((c) => c.state === "running");
  const names = [...new Set(calls.map((c) => toolName(c.name)).filter((n): n is string => !!n))];
  const name = active ? toolName(active.name) : names[0];
  return name ? { name, others: names.length - 1 } : null;
}
export function toolCounts(calls: Named[]) {
  const counts = new Map<string, number>();
  for (const call of calls) {
    const name = toolName(call.name);
    if (name) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return counts;
}
