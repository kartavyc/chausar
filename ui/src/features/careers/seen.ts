/**
 * What the owner last read of an application or email, kept in this tab only (never stored: it holds
 * someone's CV), so opening it again shows what changed since. A new tab starts with nothing seen.
 */
type Read = { fingerprint: string; lines: string[] };
const last = new Map<string, Read>();
/** The reading before the last, while the one that replaced it is still open. */
const before = new Map<string, Read>();

export function remember(id: string, fingerprint: string, lines: string[]) {
  const was = last.get(id);
  if (was && was.fingerprint !== fingerprint) before.set(id, was);
  last.set(id, { fingerprint, lines });
}
/** Done reading: the next opening compares with this one only. */
export const closed = (id: string) => before.delete(id);

/** What to compare `fingerprint` with: what was read last, if it was something else. */
export function readBefore(id: string, fingerprint: string): Read | undefined {
  const was = last.get(id);
  if (was && was.fingerprint !== fingerprint) return was;
  return was ? before.get(id) : undefined;
}

export type Diff = { kind: "same" | "added" | "removed"; text: string }[];

/** Line by line, the longest run in common kept, the rest added or removed. */
export function diff(before: string[], after: string[]): Diff {
  const n = before.length;
  const m = after.length;
  const len: number[][] = Array.from({ length: n + 1 }, () => Array<number>(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--)
      len[i]![j] =
        before[i] === after[j] ? len[i + 1]![j + 1]! + 1 : Math.max(len[i + 1]![j]!, len[i]![j + 1]!);
  const out: Diff = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (before[i] === after[j]) {
      out.push({ kind: "same", text: before[i]! });
      i++;
      j++;
    } else if (len[i + 1]![j]! >= len[i]![j + 1]!) out.push({ kind: "removed", text: before[i++]! });
    else out.push({ kind: "added", text: after[j++]! });
  }
  while (i < n) out.push({ kind: "removed", text: before[i++]! });
  while (j < m) out.push({ kind: "added", text: after[j++]! });
  return out;
}
