import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import { currentSelection, MemberRoster } from "@/features/channel-roster/members";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const review = {
  people: [
    { key: "111111-grant", name: "Uma" },
    { key: "222222-grant", name: "Uma\u202e" },
    { key: "333333-grant", name: "नील" },
  ],
  revision: "seen",
  pending_invite: true,
};
const selection = { keys: [review.people[1]!.key], revision: review.revision };

it("keeps selection bound to the exact review and current grants", () => {
  expect(currentSelection(undefined, undefined)).toBe(true);
  expect(currentSelection(selection, review)).toBe(true);
  expect(currentSelection(selection, undefined)).toBe(false);
  expect(currentSelection(selection, { ...review, revision: "changed" })).toBe(false);
  expect(currentSelection(selection, { ...review, people: review.people.slice(0, 1) })).toBe(false);
});

it("distinguishes identical names, shows pending access and labels the member search", () => {
  prefs.set({ ...original, language: "en" });
  const html = renderToStaticMarkup(
    <MemberRoster review={review} selection={selection} disabled={false} change={() => {}} />,
  );
  expect(html).toContain("<legend");
  expect(html).toContain("Search workspace members");
  expect(html).toContain("Everyone who already has access can still read this chat.");
  expect(html).toContain("An unused invitation can give another device access.");
  expect(html).toContain("Uma · 111111");
  expect(html).toContain("Uma · 222222");
  expect(html).not.toContain("\u202e");
  expect(html.match(/role="checkbox"/g)).toHaveLength(3);
  expect(html.match(/aria-checked="true"/g)).toHaveLength(1);
  expect(html).toContain("Members selected: 1");
});

it("renders Hindi controls, an empty state and a separate read-only saved roster", () => {
  prefs.set({ ...original, language: "hi" });
  const form = (people: typeof review.people) =>
    renderToStaticMarkup(<MemberRoster review={{ ...review, people }} disabled change={() => {}} />);
  const html = form(review.people);
  expect(html).toContain("कार्यस्थान के सदस्य खोजें");
  expect(html).toContain("चुने गए सदस्य: 0");
  expect(html).toContain('disabled=""');
  expect(form([])).toContain("कार्यस्थान का कोई सदस्य");
  const saved = renderToStaticMarkup(<MemberRoster review={review} disabled />);
  expect(saved).toContain("चुने गए सदस्य");
  expect(saved).toContain("नील");
  expect(saved).not.toContain("checkbox");
  expect(saved).not.toContain("search");
});
