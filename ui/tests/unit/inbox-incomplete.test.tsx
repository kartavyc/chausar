import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import { Incomplete } from "@/features/inbox/incomplete";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

it("says in both languages when words of an email may be missing", () => {
  for (const [language, words] of [
    ["en", "Some of this email&#x27;s text may be missing here."],
    ["hi", "इस ईमेल का कुछ हिस्सा यहाँ न दिख रहा हो"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <Incomplete m={{ direction: "in", meta: { body_incomplete: true } }} />,
    );
    expect(html).toContain(words);
    expect(html).toContain('role="note"');
  }
});

it("says nothing about a whole email or one of ours", () => {
  for (const m of [
    { direction: "in", meta: {} },
    { direction: "in", meta: null },
    { direction: "in", meta: { body_incomplete: "true" } },
    { direction: "out", meta: { body_incomplete: true } },
  ] as const)
    expect(renderToStaticMarkup(<Incomplete m={m} />)).toBe("");
});
