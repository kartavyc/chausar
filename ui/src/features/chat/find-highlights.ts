import { type RefObject, useLayoutEffect } from "react";

const words = /[\p{L}\p{N}\p{M}\p{Co}]+/gu;
// Match the message index's case and Latin accent folding without stripping Hindi vowel marks.
const fold = (s: string) =>
  s
    .normalize("NFD")
    .replace(/(\p{Script=Latin})\p{M}+/gu, "$1")
    .toLowerCase();

export function useFindHighlights(
  box: RefObject<HTMLDivElement | null>,
  query: string,
  ids: ReadonlySet<string> | undefined,
  active: string | undefined,
) {
  useLayoutEffect(() => {
    const log = box.current;
    if (!log || !query || !ids?.size || !CSS.highlights) return;
    const terms = (query.match(words) ?? []).slice(0, 24).map(fold);
    const prefix = terms.pop();
    if (!prefix) return;
    const draw = () => {
      const matches = new Highlight();
      const current = new Highlight();
      for (const row of log.querySelectorAll<HTMLElement>("[data-find-match]")) {
        const highlight = row.id === active ? current : matches;
        for (const body of row.querySelectorAll("[data-find-text]")) {
          const walk = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
          for (let node = walk.nextNode(); node; node = walk.nextNode()) {
            for (const word of (node.textContent ?? "").matchAll(words)) {
              const text = fold(word[0]);
              if (!text.startsWith(prefix) && !terms.includes(text)) continue;
              const range = new Range();
              range.setStart(node, word.index);
              range.setEnd(node, word.index + word[0].length);
              highlight.add(range);
            }
          }
        }
      }
      CSS.highlights.set("chat-find", matches);
      CSS.highlights.set("chat-find-active", current);
    };
    draw();
    // Older pages and live replies can change the virtual rows while find stays open.
    const watch = new MutationObserver(draw);
    watch.observe(log, { subtree: true, childList: true, characterData: true });
    return () => {
      watch.disconnect();
      CSS.highlights.delete("chat-find");
      CSS.highlights.delete("chat-find-active");
    };
  }, [box, query, ids, active]);
}

/** A long message can be on screen while the matched word is below its fold. */
export function revealFindText(log: HTMLDivElement | null) {
  const range = CSS.highlights?.get("chat-find-active")?.values().next().value;
  if (!log || !(range instanceof Range) || !log.contains(range.startContainer)) return;
  const word = range.getBoundingClientRect();
  const view = log.getBoundingClientRect();
  if (word.top < view.top || word.bottom > view.bottom)
    log.scrollTop += (word.top + word.bottom - view.top - view.bottom) / 2;
}
