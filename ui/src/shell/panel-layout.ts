import { useLayoutEffect, useState } from "react";

/** The loaded title is also what makes a preview eligible to keep or move. */
export type PanelTab = { key: string; title?: string; kept: boolean };
export type PanelGroup = { id: number; tabs: PanelTab[]; active: string };
export type Drop = { group: number; tab?: string; edge?: "top" | "bottom" };
export type Notes = Record<string, string>;
type Layout = { key: string | null; groups: PanelGroup[]; beside?: number };
export function panelMemory() {
  let layout: Layout | undefined;
  const notes = new Map<string, Notes>();
  return {
    load: () => layout,
    save: (state: Layout) => {
      // Leaving the conversation releases temporary questions and the tab picker.
      const groups = state.groups.flatMap((group) => {
        const tabs = group.tabs.filter((tab) => !/^(side-question|chat-panes):/.test(tab.key));
        if (!tabs.length) return [];
        const active = tabs.find((tab) => tab.key === group.active)?.key ?? tabs.at(-1)!.key;
        return [{ ...group, tabs, active }];
      });
      layout = { ...state, groups };
    },
    notes,
  };
}
export type PanelMemory = ReturnType<typeof panelMemory>;

const tabLimit = 6;
const groupIds = [0, 1, 2];

const groupOf = (groups: PanelGroup[], key: string | null) =>
  groups.find((group) => group.tabs.some((tab) => tab.key === key));
const panelTab = (group: PanelGroup | undefined, key: string) => group?.tabs.find((tab) => tab.key === key);

function open(groups: PanelGroup[], key: string, beside?: number) {
  const group = groupOf(groups, key) ?? groups.find((g) => g.id === beside) ?? groups[0];
  if (group?.active === key) return groups;
  const tab = panelTab(group, key) ?? { key, kept: false };
  if (!group) return [{ id: 0, tabs: [tab], active: key }];
  const tabs = group.tabs.filter((t) => t.kept || t.key === key);
  if (!tabs.includes(tab)) tabs.push(tab);
  return groups.map((g) => (g === group ? { ...g, tabs, active: key } : g));
}

function remove(groups: PanelGroup[], key: string) {
  return groups.flatMap((group) => {
    const index = group.tabs.findIndex((tab) => tab.key === key);
    if (index < 0) return [group];
    const tabs = group.tabs.filter((tab) => tab.key !== key);
    if (!tabs.length) return [];
    const active = group.active === key ? tabs[Math.max(0, index - 1)]!.key : group.active;
    return [{ ...group, tabs, active }];
  });
}

/** The URL names the selected tab. Other addresses, titles and run notes live only
 * in this mounted server/workspace/reader scope. An unkept preview is replaced on navigation. */
export function usePanelLayout(
  key: string | null,
  navigate: (key: string | null) => void,
  memory: PanelMemory,
  inChat: boolean,
) {
  const [stored, set] = useState<Layout>(() => memory.load() ?? { key, groups: key ? open([], key) : [] });
  const notes = memory.notes;
  let state = stored;
  if (stored.key !== key) {
    const next = key ? open(stored.groups, key, stored.beside) : stored.groups;
    state = { key, groups: next, beside: groupOf(next, key)?.id ?? stored.beside };
    set(state);
  }
  const { groups } = state;
  useLayoutEffect(() => memory.save(state), [memory, state]);
  const keptCount = groups.flatMap((g) => g.tabs).filter((tab) => tab.kept).length;
  const full = keptCount >= tabLimit;
  const commit = (next: PanelGroup[], active: string | null) => {
    set({ key: active, groups: next, beside: groupOf(next, active)?.id });
    navigate(active);
  };
  const update = (id: string, change: (tab: PanelTab) => PanelTab) =>
    set((s) => {
      const group = groupOf(s.groups, id);
      const tab = panelTab(group, id);
      if (!group || !tab) return s;
      const next = change(tab);
      if (next === tab) return s;
      return {
        ...s,
        groups: s.groups.map((g) =>
          g === group ? { ...g, tabs: g.tabs.map((t) => (t === tab ? next : t)) } : g,
        ),
      };
    });

  const select = (id: string) => {
    // Chat tabs can own a temporary question or a draft. Elsewhere, returning
    // to a kept item dismisses the unkept preview in the same group.
    const next = inChat
      ? groups.map((group) => (panelTab(group, id) ? { ...group, active: id } : group))
      : open(groups, id);
    commit(next, id);
  };
  const point = (id: string) => {
    if (id !== key) commit(groups, id);
  };
  const close = (id: string, whenEmpty?: string) => {
    const before = groupOf(groups, id);
    const next = remove(groups, id);
    const near = groups.findIndex((g) => g.id === before?.id);
    const fallback = next.find((g) => g.id === before?.id) ?? next[Math.max(0, near - 1)];
    const active = key === id ? (fallback?.active ?? whenEmpty ?? null) : key;
    notes.delete(id);
    commit(!next.length && active && active === whenEmpty ? open(next, active) : next, active);
    return active;
  };
  const only = (id: string) => {
    const group = groupOf(groups, id);
    const tab = panelTab(group, id);
    if (!group || !tab) return;
    for (const key of notes.keys()) if (key !== id) notes.delete(key);
    commit([{ ...group, tabs: [tab], active: id }], id);
  };
  const clear = () => {
    notes.clear();
    commit([], null);
  };
  const toggle = (id: string) => update(id, (tab) => (tab.kept || !full ? { ...tab, kept: !tab.kept } : tab));
  const label = (id: string, title: string) =>
    update(id, (tab) => (tab.title === title ? tab : { ...tab, title }));

  const canDrop = (id: string, to: Drop) => {
    const from = groupOf(groups, id);
    const target = groups.find((g) => g.id === to.group);
    const tab = panelTab(from, id);
    if (!from || !target || !tab?.title) return false;
    if (to.edge) {
      const keepsSource = from.tabs.length > 1;
      return (
        (tab.kept || !full) &&
        (from !== target || keepsSource) &&
        (groups.length < groupIds.length || !keepsSource)
      );
    }
    if (from !== target) return tab.kept || !full;
    return !!(tab.kept && to.tab && to.tab !== id && panelTab(target, to.tab)?.kept);
  };

  const move = (id: string, to: Drop) => {
    if (!canDrop(id, to)) return;
    const from = groupOf(groups, id)!;
    const target = groups.find((g) => g.id === to.group)!;
    const tab = panelTab(from, id)!;
    if (from === target && !to.edge) {
      const tabs = from.tabs.filter((t) => t !== tab);
      tabs.splice(
        from.tabs.findIndex((t) => t.key === to.tab),
        0,
        tab,
      );
      set({ ...state, groups: groups.map((group) => (group === from ? { ...group, tabs } : group)) });
      return;
    }
    const rest = remove(groups, id);
    // Placing a preview makes it a kept tab, so opening another record won't undo the layout.
    const placed = { ...tab, kept: true };
    if (to.edge) {
      const index = rest.findIndex((g) => g.id === target.id);
      const groupId = groupIds.find((candidate) => !rest.some((g) => g.id === candidate))!;
      rest.splice(index + (to.edge === "bottom" ? 1 : 0), 0, {
        id: groupId,
        tabs: [placed],
        active: id,
      });
      commit(rest, id);
    } else {
      commit(
        rest.map((group) => {
          if (group.id !== target.id) return group;
          const tabs = [...group.tabs];
          const index = tabs.findIndex((t) => t.key === to.tab);
          tabs.splice(index < 0 ? tabs.length : index, 0, placed);
          return { ...group, tabs, active: id };
        }),
        id,
      );
    }
  };

  const save = (id: string, note: Notes) => {
    notes.delete(id);
    if (
      ![note.note, note.calls, note.turns, note.tokens, note.minutes, note.dollars, note.selection].some(
        Boolean,
      )
    )
      return;
    notes.set(id, note);
    if (notes.size > tabLimit + groupIds.length) {
      const oldest = [...notes.keys()].find((k) => !groupOf(groups, k));
      if (oldest) notes.delete(oldest);
    }
  };
  const clearNote = (id: string, revision: string) => {
    if (notes.get(id)?.revision === revision) notes.delete(id);
  };
  return {
    groups,
    last: state.groups.find((group) => group.id === state.beside)?.active ?? groups[0]?.active,
    full,
    select,
    point,
    close,
    only,
    clear,
    toggle,
    label,
    canDrop,
    move,
    notes,
    save,
    clearNote,
  };
}
