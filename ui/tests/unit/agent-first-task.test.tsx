import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import type { Part } from "@/contracts";
import { Parts } from "@/features/chat/parts";

const { send } = vi.hoisted(() => ({ send: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutateAsync: send }),
}));

const question = {
  type: "question",
  id: "first_task:msg_welcome",
  text: "What would you like me to work on first?",
  options: ["Plan a first assignment", "Review open work", "Design a regular check"],
} satisfies Part;

it("renders one question with three tasks and a free-text answer in the original chat", () => {
  const card = renderToStaticMarkup(
    <Parts
      parts={[question]}
      messageId="msg_welcome"
      requestingChat="conv_welcome"
      firstTaskAgent="agt_sample"
    />,
  );
  expect(card).toContain(question.text);
  for (const option of question.options) expect(card).toContain(option);
  expect(card).toContain('aria-label="Your answer"');
  expect(card.match(/<button\b/g)).toHaveLength(4);
  expect(send).not.toHaveBeenCalled();
});

it("shows the persisted answer as text when the card is reloaded without send access", () => {
  const card = renderToStaticMarkup(
    <Parts
      parts={[{ ...question, answer: "केवल नीले बंडल गिनें।" }]}
      messageId="msg_welcome"
      requestingChat="conv_welcome"
    />,
  );
  expect(card).toContain(question.text);
  expect(card).toContain("केवल नीले बंडल गिनें।");
  expect(card).not.toContain("<form");
});

it("keeps unanswered cards read-only without access or when copied into another chat", () => {
  const noAccess = renderToStaticMarkup(
    <Parts parts={[question]} messageId="msg_welcome" requestingChat="conv_welcome" />,
  );
  const copied = renderToStaticMarkup(
    <Parts parts={[question]} messageId="msg_copy" requestingChat="conv_copy" firstTaskAgent="agt_sample" />,
  );
  for (const card of [noAccess, copied]) {
    expect(card).toContain(question.text);
    expect(card).not.toContain("<form");
  }
});
