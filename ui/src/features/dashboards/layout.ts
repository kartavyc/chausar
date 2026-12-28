import type { Dashboard, Layout, Widget } from "@/contracts";

export type Draft = Pick<Dashboard, "title" | "pages"> & { page: number; card: number };

export function start(d: Dashboard, pageId?: string, cardId?: string): Draft {
  const page = Math.max(
    0,
    d.pages.findIndex((p) => p.id === pageId),
  );
  return {
    title: d.title,
    pages: d.pages,
    page,
    card: cardId ? Math.max(0, d.pages[page]?.widgets?.findIndex((w) => w.id === cardId) ?? 0) : 0,
  };
}

/** Keep card order the same on wide screens and phones. Only reflow a page
 * explicitly rearranged by the user. Preserve all source and option data. */
export function pack(items: Widget[]): Widget[] {
  const taken: Layout[] = [];
  let row = 0;
  let next = 0;
  return items.map((w) => {
    const width = Math.max(1, Math.min(12, w.layout?.w || 6));
    const height = Math.max(1, Math.min(24, w.layout?.h || 4));
    for (; ; row++, next = 0) {
      for (let col = next; col <= 12 - width; col++) {
        if (taken.some((l) => l.x < col + width && l.x + l.w > col && l.y < row + height && l.y + l.h > row))
          continue;
        const layout = { x: col, y: row, w: width, h: height };
        next = col + width;
        taken.push(layout);
        return { ...w, layout };
      }
    }
  });
}

function moved<T>(list: T[], from: number, to: number): T[] {
  if (!list[from] || !list[to] || from === to) return list;
  const items = [...list];
  items.splice(to, 0, ...items.splice(from, 1));
  return items;
}
export function movePage(s: Draft, to: number): Draft {
  const pages = moved(s.pages, s.page, to);
  return pages === s.pages ? s : { ...s, pages, page: to };
}

function replace(s: Draft, items: Widget[], selected: number, reflow = true): Draft {
  return {
    ...s,
    card: selected,
    pages: s.pages.map((p, i) => (i === s.page ? { ...p, widgets: reflow ? pack(items) : items } : p)),
  };
}

export function reorder(s: Draft, from: number, to: number): Draft {
  const items = s.pages[s.page]?.widgets ?? [];
  const result = moved(items, from, to);
  return result === items ? s : replace(s, result, to);
}

export function setCard(s: Draft, patch: Partial<Widget>): Draft {
  const items = s.pages[s.page]?.widgets ?? [];
  return replace(
    s,
    items.map((w, i) => (i === s.card ? { ...w, ...patch } : w)),
    s.card,
    !!patch.layout,
  );
}

export function addCard(s: Draft, card: Widget): Draft {
  const items = s.pages[s.page]?.widgets ?? [];
  if (items.length >= 40) return s;
  return replace(s, [...items, card], items.length);
}

export { addCard as addNote };

export function toPage(s: Draft, target: number): Draft {
  const items = s.pages[s.page]?.widgets ?? [];
  const dest = s.pages[target];
  const widget = items[s.card];
  if (!dest || target === s.page || !widget || (dest.widgets?.length ?? 0) >= 40) return s;
  const remaining = items.filter((_, i) => i !== s.card);
  const next = replace(s, remaining, 0);
  const widgets = [...(dest.widgets ?? []), widget];
  return replace({ ...next, page: target }, widgets, widgets.length - 1);
}
