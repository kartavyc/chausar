import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { InboxMessage, ThreadView } from "@/contracts";
import { SavedDraft } from "@/features/inbox/saved-draft";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

it("explains a held Sendblue draft and requires review when the conversation changes", () => {
  const draft: InboxMessage = {
    id: "held",
    thread_id: "thread",
    direction: "out",
    author: "owner",
    sent_at: 1,
    received_at: 1,
    text: "Please check the date",
    delivery: "draft",
    attachments: [],
    error: "140 Sendblue messages have gone unanswered. Wait for this person to reply.",
    meta: { reply_route: "line", reply_revision: "before" },
  };
  const send = vi.fn();
  const show = (revision: string) =>
    renderToStaticMarkup(
      <SavedDraft
        draft={draft}
        route="line"
        view={{ thread: { channel: "sendblue" }, messages: [draft], reply_revision: revision } as ThreadView}
        recipient="+15550001111"
        busy={false}
        occupied={false}
        send={send}
        reuse={vi.fn()}
      />,
    );
  expect(show("before")).toContain("Wait for this person to reply.");
  expect(show("after")).toContain("Use text in new reply");
  prefs.set({ ...original, language: "hi" });
  expect(show("before")).toContain("इस व्यक्ति के जवाब का इंतज़ार करें।");
  expect(send).not.toHaveBeenCalled();
});
