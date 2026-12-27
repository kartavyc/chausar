import { inQuotedLine } from "./composer-tokens";

/** Keep a half-finished search out of an ordinary message, even on reload
 * or after Escape. Backticks and quoted examples remain ordinary text. */
export function unfinishedSearch(text: string) {
  for (const match of text.matchAll(/(?:^|\s)((?:[@/](file|tool)|@(tab|skill)):[^\s@/]*)(?=\s|$)/giu)) {
    const end = match.index + match[0].length;
    const start = end - match[1]!.length;
    if (!inQuotedLine(text, start)) return { start, end, kind: (match[2] ?? match[3])!.toLowerCase() };
  }
}
