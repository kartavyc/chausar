import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import {
  chatOrder,
  keepOpenUnread,
  listUnread,
  orderCursor,
  unreadGroupHeadings,
} from "@/features/chat/chat-order";

const row = (id: string, fields?: Partial<Conversation>) =>
  ({ id, pinned: false, unread: 0, created_at: 20, last_at: 60, state: "open", ...fields }) as Conversation;

afterEach(() => vi.unstubAllGlobals());

describe("chat order", () => {
  it("uses the existing recent default for missing and invalid saved values", () => {
    for (const invalid of [null, undefined, "", "manual", "__proto__", { order: "created" }]) {
      expect(chatOrder(invalid)).toBe("recent");
    }
    expect(chatOrder("unread_first")).toBe("unread_first");
  });

  it("persists only the choice to the app profile", async () => {
    vi.resetModules();
    const setItem = vi.fn();
    vi.stubGlobal("localStorage", { getItem: () => null, setItem });
    const { setChatOrder } = await import("@/features/chat/chat-order");
    setChatOrder("unread_group");
    expect(setItem).toHaveBeenCalledExactlyOnceWith("chausar.chat-order", '{"order":"unread_group"}');
  });

  it("includes the active sort keys in an immutable cursor and skips archived and pinned unread ranks", () => {
    const chat = row("cnv_new", { unread: 2 });
    expect(orderCursor(chat, "recent")).toEqual({ id: chat.id, pinned: false, last_at: 60 });
    expect(orderCursor(chat, "created")).toMatchObject({ last_at: 60, created_at: 20 });
    expect(orderCursor(chat, "unread_group")).toMatchObject({ created_at: 20, unread: true });
    expect(orderCursor(row("cnv_quiet", { unread: 1, state: "archived" }), "unread_first").unread).toBe(
      false,
    );
    expect(listUnread(row("cnv_pinned", { unread: 1, pinned: true }))).toBe(false);
    chat.unread = 0;
    expect(orderCursor(chat, "unread_first").unread).toBe(false);
  });

  it("holds only the current row after its unread badge clears, even if it dropped out of the page", () => {
    const pin = row("cnv_pin", { pinned: true });
    const high = row("cnv_z", { unread: 1 });
    const low = row("cnv_a", { unread: 1 });
    const current = row("cnv_b");
    const read = row("cnv_read", { last_at: 100 });
    const expected = [pin, high, current, low, read];
    expect(keepOpenUnread([pin, high, low, read, current], current)).toEqual(expected);
    expect(keepOpenUnread([pin, high, low, read], current)).toEqual(expected);
    expect(unreadGroupHeadings(expected, current.id)).toEqual({ firstUnread: 1, afterUnread: 4 });
    expect(unreadGroupHeadings([pin, read])).toEqual({ firstUnread: -1, afterUnread: -1 });
    expect(current.unread).toBe(0);
  });
});
