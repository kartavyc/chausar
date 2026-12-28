import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { PhoneReview } from "@/contracts";
import {
  ConversationDisclosure,
  ConversationTurn,
  ownPhoneConversation,
} from "@/features/inbox/phone-conversation";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const review: PhoneReview = {
  request: { line_id: "line-1", peer: "+12025550102", language: "hindi", message: "Fictional words" },
  account: "fictional account",
  from: "+12025550101",
  to: "+12025550102",
  spoken: "Fictional words",
  rate: "0.02",
  estimate: { currency: "USD", minor: 2 },
  consent_id: "consent-1",
  review_id: "review-1",
  expires_at: 2000,
  conversation_prompts: {
    disclosure: "Fictional disclosure",
    opt_in: "Press 1 to agree",
    listen: "Fictional speech prompt",
  },
};

it("revokes the approved grant when the panel closes before the dial acknowledgement", async () => {
  const close = vi.fn();
  const key = { line_id: review.request.line_id, review_id: review.review_id };
  const grant = ownPhoneConversation(key, close);
  const accept = vi.fn();
  const dial = Promise.withResolvers<void>();
  const completion = dial.promise.then(() => {
    if (grant.owns(review.review_id)) accept();
  });
  expect(grant.owns(review.review_id)).toBe(true);
  grant.close();
  expect(close).toHaveBeenCalledExactlyOnceWith(key);
  dial.resolve();
  await completion;
  grant.close();
  expect(close).toHaveBeenCalledTimes(1);
  expect(accept).not.toHaveBeenCalled();
});

it("closes the grant through its original workspace binding when the panel changes workspace", () => {
  const close = vi.fn();
  const key = { line_id: review.request.line_id, review_id: review.review_id };
  const previous = ownPhoneConversation(key, (target) => close("previous workspace", target));
  previous.close();
  const next = ownPhoneConversation({ line_id: "line-2", review_id: "review-2" }, (target) =>
    close("next workspace", target),
  );
  expect(close).toHaveBeenCalledExactlyOnceWith("previous workspace", key);
  expect(previous.owns(review.review_id)).toBe(false);
  expect(next.owns(review.review_id)).toBe(false);
  expect(next.owns("review-2")).toBe(true);
});

it("renders the exact reviewed consent prompts only when a reply was requested", () => {
  const optional = renderToStaticMarkup(<ConversationDisclosure review={review} />);
  expect(optional).toContain('lang="hi"');
  expect(optional).toContain("Fictional disclosure");
  expect(optional).toContain("Press 1 to agree");
  expect(optional).toContain("Fictional speech prompt");
  expect(
    renderToStaticMarkup(<ConversationDisclosure review={{ ...review, conversation_prompts: undefined }} />),
  ).toBe("");
});

const controls = {
  draft: "Draft response",
  write: vi.fn(),
  edit: vi.fn(),
  reviewResponse: vi.fn(),
  speakResponse: vi.fn(),
  reviewing: false,
};

it("renders caller text as text and enables confirmation only for the exact reviewed response", () => {
  const text = "<script>Fictional caller</script>";
  const waiting = renderToStaticMarkup(
    <ConversationTurn view={{ state: "waiting_for_consent" }} {...controls} />,
  );
  expect(waiting).toContain("Waiting for the caller to opt in.");
  expect(waiting).not.toContain("<button");
  const view = { state: "reply_ready", text, remaining_ms: 10000 } as const;
  const draft = renderToStaticMarkup(<ConversationTurn view={view} {...controls} />);
  expect(draft).toContain("&lt;script&gt;Fictional caller&lt;/script&gt;");
  expect(draft).not.toContain("<script>");
  expect(draft).toContain("Review exact response");
  expect(draft).not.toContain("Approve and speak this response");
  for (const [language, confirm] of [
    ["en", "Approve and speak this response"],
    ["hi", "मंज़ूरी दें और यह जवाब बोलें"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <ConversationTurn
        view={view}
        review={{
          id: "review-1",
          call_id: "fictional-call",
          recipient: "+12025550102",
          language: "english",
          request: { key: { line_id: "line-1", review_id: "dial-1" }, message: "Exact reviewed words" },
        }}
        {...controls}
      />,
    );
    expect(html).toContain(confirm);
    expect(html).toContain("Exact reviewed words");
    expect(html).toContain("fictional-call");
    expect(html).toContain("+12025550102");
    expect(html).not.toContain("Draft response");
  }
});
