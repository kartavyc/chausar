/** Keep a half-finished search out of an ordinary message, even on reload
 * or after Escape. Backticks and quoted examples remain ordinary text. */
export function unfinishedSearch(text: string) {
  const match = /(?:^|\s)(@(file|tool|tab):[^\s@/]*)(?=\s|$)/iu.exec(text);
  if (!match) return;
  const end = match.index + match[0].length;
  const start = end - match[1]!.length;
  return { start, end, kind: match[2]!.toLowerCase() };
}
