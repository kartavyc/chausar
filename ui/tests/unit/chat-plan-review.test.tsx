import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import type { QuestionPart } from "@/engine";
import { Parts } from "@/features/chat/parts";

const { owner, answer } = vi.hoisted(() => ({ owner: vi.fn(() => true), answer: vi.fn() }));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutate: answer }),
  useHas: () => true,
}));
vi.mock("@/features/agents/use-agents", async (original) => ({
  ...(await original<typeof import("@/features/agents/use-agents")>()),
  useWho: () => ({ actor: () => "Sample agent" }),
}));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: owner,
  useMay: () => true,
}));

const plan: QuestionPart = {
  type: "question",
  id: "pln_example",
  options: ["Yes, start", "No, I want changes"],
  text: [
    "Start with this plan?",
    "1. Read **inventory** and [Yes, start](chausar:file/inventory).",
    '2. Compare ![shelf](https://preview.invalid/a.png) with <img src="https://preview.invalid/b.png">.',
    "After your yes it may do anything it is allowed to do, not only these steps.",
  ].join("\n"),
};

it("formats the exact approval snapshot and keeps model markup inert", () => {
  owner.mockReturnValue(true);
  const html = renderToStaticMarkup(<Parts parts={[plan]} />);

  expect(html).toContain("<strong>inventory</strong>");
  expect(html).toContain("[shelf]");
  expect(html).toContain("[Yes, start](chausar:file/inventory)");
  expect(html).toContain("&lt;img src=");
  expect(html).not.toMatch(/<(a|img)\b/);
  expect(html).not.toContain("href=");
  expect(html.match(/<button\b[^>]*>Yes, start<\/button>/g)).toHaveLength(1);
  expect(answer).not.toHaveBeenCalled();
});

it("displays the proposal without a start control for a member or a withdrawn plan", () => {
  owner.mockReturnValue(false);
  const member = renderToStaticMarkup(<Parts parts={[plan]} />);
  expect(member).toContain("<strong>inventory</strong>");
  expect(member).not.toContain("<form");

  owner.mockReturnValue(true);
  const withdrawn = renderToStaticMarkup(<Parts parts={[{ ...plan, gone: "The plan has changed." }]} />);
  expect(withdrawn).toContain("The plan has changed.");
  expect(withdrawn).not.toContain("<form");
});

it("reports the active step's position when steps are worked out of order", () => {
  const html = renderToStaticMarkup(
    <Parts
      parts={[
        {
          type: "plan",
          steps: [
            { text: "Count the boxes", state: "pending" },
            { text: "Check the stock sheet", state: "active" },
          ],
        },
      ]}
    />,
  );
  expect(html).toContain("Step 2 of 2");
});
