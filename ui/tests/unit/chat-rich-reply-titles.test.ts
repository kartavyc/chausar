import { afterEach, expect, test, vi } from "vitest";
import { conversationPreview } from "@/features/chat/summary";
import { browserNotice } from "@/features/home/notice-delivery";

const { preferences } = vi.hoisted(() => ({
  preferences: { desktopNotices: true, noticePreviews: false, noticesMutedUntil: 0 },
}));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => preferences } }));
vi.mock("@/i18n", () => ({ t: (text: string) => text }));

afterEach(() => {
  vi.unstubAllGlobals();
});

test("preserves plain and titled excerpts and labels legacy visual excerpts", () => {
  expect(conversationPreview("Stage & seating")).toBe("Stage & seating");
  expect(conversationPreview("A plain reply.")).toBe("A plain reply.");
  expect(conversationPreview("```html <p>Legacy source…")).toBe("Page preview");
  expect(conversationPreview('```poster [{"headline":"Legacy source…')).toBe("Post designs");
});

test("notification delivery reads preview and mute settings before exposing a title", () => {
  const shown = vi.fn();
  class LocalNotice {
    static permission = "granted";
    constructor(title: string, options: NotificationOptions) {
      shown(title, options.body);
    }
  }
  vi.stubGlobal("window", { Notification: LocalNotice });
  vi.stubGlobal("Notification", LocalNotice);
  const deliver = () => browserNotice("Work finished", "Stage & seating", "fixture");
  deliver();
  expect(shown).toHaveBeenLastCalledWith("Chausar", "Open Chausar to see the update.");
  preferences.noticePreviews = true;
  deliver();
  expect(shown).toHaveBeenLastCalledWith("Work finished", "Stage & seating");
  preferences.noticesMutedUntil = Date.now() + 60_000;
  expect(deliver()).toBeUndefined();
  expect(shown).toHaveBeenCalledTimes(2);
});
