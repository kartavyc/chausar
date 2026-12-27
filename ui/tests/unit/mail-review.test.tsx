import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Approval } from "@/contracts";
import { yesLabel } from "@/features/approvals/card";
import { EmailReview } from "@/features/approvals/email";
import { EditWords } from "@/features/approvals/payload";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

it("keeps blind copies distinct and editable in both direct Gmail reviews", () => {
  const input = {
    to: "team@example.test",
    cc: "copy@example.test",
    bcc: "private@example.test",
    text: "Details",
  };
  const review = {
    tool: "gmail.send",
    effect: "send",
    input,
    facts: {
      connector: "gmail",
      shown: [
        { label: "To", text: input.to },
        { label: "Cc", text: input.cc },
        { label: "Bcc", text: input.bcc },
        { label: "From", text: "desk@example.test" },
        { label: "Message", text: input.text },
      ],
    },
  } as Approval;
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const card = renderToStaticMarkup(<EmailReview approval={review} />).replace(/<[^>]+>/g, "");
    const edit = renderToStaticMarkup(<EditWords input={input} onChange={() => {}} />);
    const blind = language === "hi" ? "गुप्त प्रतिलिपि (Bcc)" : "Bcc";
    expect(card).toContain(blind + input.bcc);
    expect(card).toContain(language === "hi" ? "Gmail का मसौदा" : "Gmail draft");
    expect(card.match(/private@example\.test/g)).toHaveLength(1);
    expect(edit).toContain(blind);
    expect(edit).toContain('value="private@example.test"');
  }
});

it("names a move explicitly even though it needs deletion permission", () => {
  const move = { tool: "mail.move", effect: "delete", facts: {} } as const;
  expect(yesLabel(move)).toBe("Move emails");
  prefs.set({ ...original, language: "hi" });
  expect(yesLabel(move)).toBe("ईमेल ले जाएँ");
});
