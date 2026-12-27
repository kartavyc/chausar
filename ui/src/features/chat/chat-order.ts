import type { Conversation } from "@/contracts";
import { store, useStore } from "@/kit/store";

const defaultOrder = "recent";
export const chatOrders = ["recent", "created", "unread_group", "unread_first"] as const;
export type ChatOrder = (typeof chatOrders)[number];

const preference = store<{ order: ChatOrder }>("chausar.chat-order", { order: defaultOrder });

export function chatOrder(value: unknown): ChatOrder {
  return chatOrders.find((option) => option === value) ?? defaultOrder;
}

export const useChatOrder = () => useStore(preference, ({ order }) => chatOrder(order));
export const setChatOrder = (order: ChatOrder) => preference.set({ order: chatOrder(order) });

export function listUnread(chat: Conversation) {
  return !chat.pinned && chat.state !== "archived" && chat.unread > 0;
}

export function unreadGroupHeadings(rows: Conversation[], retainedId?: string) {
  const unread = (row: Conversation) => listUnread(row) || row.id === retainedId;
  const firstUnread = rows.findIndex(unread);
  const afterUnread = firstUnread < 0 ? -1 : rows.findIndex((row, i) => i > firstUnread && !unread(row));
  return { firstUnread, afterUnread };
}

export function orderCursor(chat: Conversation, order: ChatOrder) {
  const { id, pinned, last_at, created_at } = chat;
  return {
    id,
    pinned,
    last_at,
    ...(order === "created" || order === "unread_group" ? { created_at } : {}),
    ...(order === "unread_group" || order === "unread_first" ? { unread: listUnread(chat) } : {}),
  };
}

/** Work out the display position of a still-open chat after its unread count clears. */
export function keepOpenUnread(rows: Conversation[], current: Conversation) {
  const next = rows.filter((row) => row.id !== current.id);
  const before = next.findIndex(
    (row) =>
      !row.pinned &&
      (!listUnread(row) ||
        row.last_at < current.last_at ||
        (row.last_at === current.last_at && row.id < current.id)),
  );
  next.splice(before === -1 ? next.length : before, 0, current);
  return next;
}
