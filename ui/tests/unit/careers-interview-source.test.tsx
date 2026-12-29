import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { InterviewSource } from "@/features/careers/interview-source";
import { date } from "@/kit/format";
import { prefs } from "@/kit/prefs";

const screen = vi.hoisted(() => ({ narrow: true }));
vi.mock("@/shell/layout", () => ({ useNarrow: () => screen.narrow }));

const original = prefs.get();
afterEach(() => {
  screen.narrow = true;
  prefs.set(original);
});

const dated = Date.UTC(2025, 9, 7, 10);
function render(source: string, review = true) {
  return renderToStaticMarkup(
    <InterviewSource reference={{ source, dated, id: "message-1" }} review={review} />,
  );
}

it("summarizes the dated source on phones and keeps the exact reference inside the disclosure", () => {
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const day = date(dated);
    for (const [source, en, hi] of [
      ["email", "an email", "ईमेल"],
      ["invitation", "a calendar invitation", "कैलेंडर निमंत्रण"],
      ["message", "a message", "संदेश"],
      ["Inbox {day}", "Inbox {day}", "Inbox {day}"],
    ] as const) {
      const [summary, details] = render(source).split("</summary>");
      expect(summary).toContain(
        language === "hi" ? `${day} के ${hi} से समय तय हुआ` : `Time set by ${en} dated ${day}`,
      );
      expect(summary).not.toMatch(/ open=|message-1/);
      expect(details).toContain(language === "hi" ? "संदर्भ message-1" : "Reference message-1");
    }
  }
});

it("exposes the reference by default during a desktop calendar discrepancy", () => {
  screen.narrow = false;
  expect(render("email")).toMatch(/<details[^>]* open=.*message-1/);
  expect(render("email", false)).not.toContain(" open=");
});
