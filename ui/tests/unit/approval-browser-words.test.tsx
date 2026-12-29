import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Shown } from "@/contracts";
import { intentTranslation, reviewText } from "@/features/approvals/review-words";
import { ChangedList, ShownList } from "@/features/approvals/shown";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const order = {
  label: "The agent says",
  written: true,
  text: '"Place order" looks like paying ("place order").',
};

function render(row: Shown, tool: string) {
  return renderToStaticMarkup(<ShownList shown={[row]} tool={tool} />).replaceAll("&quot;", '"');
}

it("keeps both the Hindi reading and the exact original in the unverified group", () => {
  prefs.set({ ...original, language: "en" });
  const en = render(order, "browser.pay");
  expect(en).toContain("“The agent says”");
  expect(en).toContain(order.text);
  expect(en).not.toContain("<details");
  prefs.set({ ...original, language: "hi" });
  const hi = render(order, "browser.pay");
  expect(hi).toMatch(/data-written=.*“एजेंट कहता है”.*"Place order" से लगता है कि भुगतान होगा \("place order"\)।/);
  expect(hi).not.toContain("The agent says");
  const [main, disclosure] = hi.split("<details");
  expect(main).not.toContain("looks like");
  expect(disclosure).toContain("मूल संदेश");
  expect(disclosure).toContain(order.text);
  expect(disclosure).not.toContain(" open=");
});

it("preserves the two quoted values literally for all three browser intents", () => {
  prefs.set({ ...original, language: "hi" });
  for (const [tool, label, word, phrase, hindi] of [
    ["browser.pay", "Pay $& {word} ₹25", "pay", "paying", "भुगतान होगा"],
    ["browser.publish", "Publish 14 November", "publish", "publishing", "कुछ प्रकाशित होगा"],
    ["browser.send", "Send $1 {label}", "send", "sending something", "कुछ भेजा जाएगा"],
  ] as const) {
    const row = { ...order, text: `"${label}" looks like ${phrase} ("${word}").` };
    expect(intentTranslation(row, tool)).toBe(`"${label}" से लगता है कि ${hindi} ("${word}")।`);
    expect(intentTranslation(row, "browser.pay")).toBe(intentTranslation(row, tool));
    expect(reviewText(row, tool)).toBe(row.text);
  }
});

it("does not translate arbitrary statements, marked text, caller labels or page text", () => {
  prefs.set({ ...original, language: "hi" });
  for (const text of [
    "The page says",
    "No standing permission covers this yet.",
    `Approved. ${order.text}`,
    `${order.text} Safe to approve.`,
    '"Place order" looks like paying ("unrelated").',
    '"Place order" looks like paying ("place order")." looks like paying ("order").',
  ]) {
    const html = render({ ...order, text }, "browser.pay");
    expect(html).toContain(text);
    expect(html).not.toContain("<details");
  }
  const marked = render({ ...order, display: "Place [U+200B] order" }, "browser.pay");
  expect(marked).toContain("Place [U+200B] order");
  expect(marked).not.toContain(order.text);
  expect(render(order, "files.write")).toContain("“The agent says”");
  expect(render({ ...order, label: "To" }, "browser.pay")).toContain("“To”");
  expect(render({ ...order, written: false, label: "Page text" }, "browser.pay")).toContain(order.text);
  for (const tool of ["files.write", "browser.send", "browser.publish"])
    expect(intentTranslation(order, tool)).toBeUndefined();
});

it("keeps both sides of a changed agent statement literal even if they match engine sentences", () => {
  prefs.set({ ...original, language: "hi" });
  const change = {
    label: order.label,
    before: "The page says",
    after: "No standing permission covers this yet.",
  };
  const html = renderToStaticMarkup(<ChangedList changes={[change]} />);
  expect(html).toContain(change.before);
  expect(html).toContain(change.after);
});
