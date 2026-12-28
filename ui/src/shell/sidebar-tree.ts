import type { Agent, Conversation, DirectPeople } from "@/contracts";
import { agentName, cleanText } from "@/features/agents/names";
import { display } from "@/features/chat/direct-name";
import { t } from "@/i18n";
import { groupAgentsByFolder } from "./agent-folders";

export type SidebarChannel = Pick<
  Conversation,
  "id" | "workspace_id" | "kind" | "state" | "title" | "unread" | "pinned"
>;

export type Entry = {
  id: string;
  label: string;
  unread: number;
  pinned: boolean;
} & (
  | { kind: "agents"; agent: Agent }
  | { kind: "channels"; chat: string }
  | { kind: "people"; me: string; peer: string }
);
export type AgentEntry = Extract<Entry, { kind: "agents" }>;

export type Folder = { id: string; label: string };
export type Pin = "top" | "folder";
export type Layout = {
  folders: string[];
  parent: Record<string, string>;
  pins: Record<string, Pin>;
  order: string[];
  closed: string[];
};

export const emptyLayout: Layout = { folders: [], parent: {}, pins: {}, order: [], closed: [] };

export function readLayout(raw: string | null): Layout {
  if (!raw) return emptyLayout;
  try {
    const { folders, parent, pins, order, closed } = JSON.parse(raw);
    const ids = (a: unknown): a is string[] =>
      Array.isArray(a) && a.every((id) => typeof id === "string") && new Set(a).size === a.length;
    if (
      ids(folders) &&
      folders.every((id) => /^f:[a-z0-9-]+$/.test(id)) &&
      ids(order) &&
      ids(closed) &&
      parent &&
      typeof parent === "object" &&
      Object.values(parent).every((id) => typeof id === "string") &&
      pins &&
      typeof pins === "object" &&
      Object.values(pins).every((pin) => pin === "top" || pin === "folder")
    )
      return { folders, parent, pins, order, closed };
  } catch {
    // An interrupted write must never make a workspace inaccessible.
  }
  return emptyLayout;
}

// Rebuild all entries from current, authorized results.
// Engine groups have no IDs, so use their oldest visible member as a stable anchor.
export function sidebarTree(
  layout: Layout,
  labels: Map<string, string>,
  workspace: string,
  agents: Agent[],
  chats: SidebarChannel[],
  people?: DirectPeople,
) {
  const entries: Entry[] = [];
  const folders: Folder[] = [];
  const defaults = new Map<string, string>();
  const add = (agent: Agent, parent: string) => {
    const id = "a:" + agent.id;
    defaults.set(id, parent);
    entries.push({
      id,
      kind: "agents",
      agent,
      label: agentName(agent),
      unread: agent.unread,
      pinned: agent.pinned,
    });
  };
  const destinations = new Set(Object.values(layout.parent));
  const grouped = groupAgentsByFolder(agents, workspace);
  for (const agent of grouped.ungrouped) add(agent, "");
  for (const group of grouped.folders) {
    const first = group.agents.reduce((a, b) =>
      a.created_at < b.created_at || (a.created_at === b.created_at && a.id < b.id) ? a : b,
    );
    const id = "g:" + first.id;
    for (const agent of group.agents) add(agent, id);
    if (group.agents.some((a) => layout.parent["a:" + a.id] === undefined) || destinations.has(id))
      folders.push({ id, label: labels.get(id) ?? group.folder });
  }
  for (const chat of chats) {
    if (chat.workspace_id !== workspace || chat.kind !== "group" || chat.state === "archived") continue;
    entries.push({
      id: "c:" + chat.id,
      kind: "channels",
      chat: chat.id,
      label: cleanText(chat.title) || t("New team chat"),
      unread: chat.unread,
      pinned: chat.pinned,
    });
  }
  for (const peer of people?.peers ?? []) {
    if (!people || peer.key === people.me) continue;
    entries.push({
      id: "p:" + peer.key,
      kind: "people",
      me: people.me,
      peer: peer.key,
      label: display(peer, people.peers),
      unread: peer.unread,
      pinned: false,
    });
  }
  layout.folders.forEach((id, i) =>
    folders.push({ id, label: labels.get(id) ?? t("Folder {n}", { n: i + 1 }) }),
  );
  const byId = new Map(folders.map((f) => [f.id, f]));
  const entryById = new Map(entries.map((e) => [e.id, e]));
  const parent = (id: string) => {
    const to = layout.parent[id] ?? defaults.get(id) ?? "";
    if (!byId.has(to)) return "";
    // Reject cycles and excessive depth even for an edited browser preference.
    if (byId.has(id)) {
      let ancestor = to;
      for (let depth = 1; byId.has(ancestor); depth++) {
        if (ancestor === id || depth >= 3) return "";
        ancestor = layout.parent[ancestor] ?? "";
      }
    }
    return to;
  };
  function path(id: string): Folder[] {
    const folder = byId.get(id);
    return folder ? [...path(parent(id)), folder] : [];
  }
  const pos = new Map(layout.order.map((id, i) => [id, i]));
  const rank = (id: string) => pos.get(id) ?? Infinity;
  const order = (a: Folder, b: Folder) => rank(a.id) - rank(b.id);
  folders.sort(order);
  const nested = Map.groupBy(folders, (f) => parent(f.id));
  const children = (id: string) => nested.get(id) ?? [];
  const pin = (id: string) => (layout.pins[id] === "folder" && !parent(id) ? undefined : layout.pins[id]);
  const groups = Map.groupBy(entries, (e) => (pin(e.id) === "top" ? "top" : parent(e.id)));
  for (const group of groups.values())
    group.sort((a, b) => Number(!!pin(b.id)) - Number(!!pin(a.id)) || order(a, b));
  const rows = (id: string) => groups.get(id) ?? [];
  const sections = [
    { id: "agents", label: t("Agents") },
    { id: "channels", label: t("Channels") },
    { id: "people", label: t("People") },
  ]
    .sort(order)
    .map((s) => ({ ...s, rows: rows("").filter((e) => e.kind === s.id) }))
    .filter((s) => s.rows.length);
  const below = (id: string): Entry[] => [...rows(id), ...children(id).flatMap((f) => below(f.id))];
  function height(id: string): number {
    return byId.has(id) ? 1 + Math.max(0, ...children(id).map((f) => height(f.id))) : 0;
  }
  function accepts(id: string, to: string) {
    if (!byId.has(id) && !entryById.has(id)) return false;
    const ancestors = path(to);
    return (!to || byId.has(to)) && !ancestors.some((f) => f.id === id) && ancestors.length + height(id) <= 3;
  }
  function canMove(id: string, to: string) {
    // The return folder only becomes the visible parent when the top pin moves into it.
    return (parent(id) !== to || pin(id) === "top") && accepts(id, to);
  }
  function move(id: string, to: string, nextPin: Pin | null = to && pin(id) ? "folder" : null): Layout {
    if (!accepts(id, to)) return layout;
    const pins = { ...layout.pins };
    if (nextPin && (to || nextPin === "top")) pins[id] = nextPin;
    else delete pins[id];
    const open = path(to).map((f) => f.id);
    const entry = entryById.get(id);
    if (nextPin !== "top") open.push("all");
    if (!to && entry) open.push("unassigned", entry.kind);
    // Pinning alone must not override later group changes on the Agents page.
    const parents = { ...layout.parent };
    if (to === (defaults.get(id) ?? "")) delete parents[id];
    else parents[id] = to;
    return {
      ...layout,
      parent: parents,
      pins,
      closed: layout.closed.filter((k) => !open.includes(k)),
    };
  }
  function remove(id: string): Layout {
    const next = {
      ...layout,
      folders: layout.folders.filter((f) => f !== id),
      parent: { ...layout.parent },
      pins: { ...layout.pins },
      closed: layout.closed.filter((k) => k !== id),
      order: layout.order.filter((k) => k !== id),
    };
    const to = parent(id);
    delete next.parent[id];
    // Promote direct children, including temporarily unavailable rows and top pins.
    for (const k of new Set([...Object.keys(next.parent), ...defaults.keys()])) {
      if ((next.parent[k] ?? defaults.get(k)) !== id) continue;
      next.parent[k] = to;
      if (!to && next.pins[k] === "folder") delete next.pins[k];
    }
    return next;
  }
  return {
    entries,
    folders,
    sections,
    parent,
    path,
    pin,
    rows,
    children,
    below,
    accepts,
    canMove,
    move,
    remove,
  };
}
export type SidebarTree = ReturnType<typeof sidebarTree>;

export function reorder(layout: Layout, siblings: Folder[], id: string, target: string, after: boolean) {
  const ids = siblings.map((s) => s.id).filter((k) => k !== id);
  const at = ids.indexOf(target);
  if (at < 0) return layout;
  ids.splice(at + Number(after), 0, id);
  const changed = new Set(ids);
  return { ...layout, order: [...layout.order.filter((k) => !changed.has(k)), ...ids] };
}
