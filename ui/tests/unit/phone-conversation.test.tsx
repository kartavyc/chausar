import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import {
  ConversationDisclosure,
  ConversationTurn,
  type ConversationReview,
} from "@/features/inbox/phone-conversation";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const review = {
  request: { language: "hindi" },
  conversation_prompts: {
    disclosure: "Fictional disclosure",
    opt_in: "Press 1 to agree",
    listen: "Fictional speech prompt",
  },
} as const as ConversationReview;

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
