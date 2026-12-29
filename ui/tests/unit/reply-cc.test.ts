import { afterEach, expect, it } from "vitest";
import { copyWarning, editCc, replyAll, savedCopies, typedOnly } from "@/features/inbox/copies";
import { prefs } from "@/kit/prefs";
import type { InboxMessage } from "@/contracts";

const original = prefs.get();
afterEach(() => prefs.set(original));
const offer = { source: "latest", mailbox_updated_at: 2 };
const candidates = ["buyer@example.test", "clerk@example.test"];

it("removes only automatic entries, keeping addresses typed before and after Reply all", () => {
  const typed = editCc(undefined, "BUYER@example.test; manual@example.test", offer);
  const first = replyAll(typed, candidates);
  expect(first.on).toBe(false);
  const on = first.toggle(offer)!;
  expect(on.added).toEqual(["clerk@example.test"]);
  const extra = editCc(on, on.value + ", extra@example.test", offer)!;
  expect(replyAll(extra, candidates).on).toBe(true);
  expect(replyAll(extra, candidates).toggle(offer)?.value).toBe(
    "BUYER@example.test, manual@example.test, extra@example.test",
  );
  const changed = editCc(extra, "manual@example.test, clerk@example.test", offer)!;
  expect(replyAll(changed, candidates).on).toBe(false);
  expect(typedOnly(changed)).toBe("manual@example.test");
  const removed = editCc(changed, "manual@example.test", offer);
  const retyped = editCc(removed, changed.value, offer)!;
  expect(typedOnly(retyped)).toBe(changed.value);
  expect(replyAll(replyAll(undefined, candidates).toggle(offer), candidates).toggle(offer)).toBeUndefined();
});

it("keeps an oversized list visible but blocks delivery, counting the primary too", () => {
  const to = "reader@example.test";
  const many = Array.from({ length: 50 }, (_, i) => "p" + i + "@example.test");
  const all = replyAll(undefined, many).toggle(offer)!;
  expect(all.added).toEqual(many);
  expect(copyWarning(to, many.slice(1).join(","))).toBeUndefined();
  expect(copyWarning(to, all.value)).toContain("50");
  expect(copyWarning(to, to.toUpperCase())).toBeTruthy();
  expect(copyWarning(to, "a@example.test,,b@example.test")).toBeTruthy();
  prefs.set({ ...original, language: "hi" });
  expect(copyWarning(to, all.value)).toContain("अधिकतम 50");
});

it("only carries the exact saved owner's review and reply source into confirmation", () => {
  const cc = { addresses: candidates.join(","), reply_source: offer.source, mailbox_updated_at: 2 };
  const draft = {
    author: "owner",
    direction: "out",
    meta: { owner_cc: cc, cc_review: "approved" },
  } as InboxMessage;
  expect(savedCopies(draft)).toEqual({ ...cc, review: "approved" });
  expect(savedCopies({ ...draft, direction: "in" })).toBeUndefined();
  expect(savedCopies({ ...draft, author: "agent:desk" })).toBeUndefined();
});
