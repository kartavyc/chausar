import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { EngineError } from "@/engine/client";
import { RoleReviewIssue, ScopeReview } from "@/features/settings/device-custom-role-review";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const agents = [
  { id: "story", name: "Story assistant" },
  { id: "review", name: "Review assistant" },
  { id: "new", name: "New assistant" },
];

describe.each([
  ["en", "Read chats", "Manage agent", "No access", "previously", "Refresh roles", "will be closed"],
  ["hi", "चैट पढ़ें", "एजेंट संभालें", "कोई ऐक्सेस नहीं", "पहले", "भूमिकाएँ फिर से लोड करें", "बंद हो जाएगी"],
] as const)("custom role review in %s", (language, view, manage, noAccess, previously, refresh, closed) => {
  it("shows each downgrade and hides agents that had no grant", () => {
    prefs.set({ ...original, language });
    const markup = renderToStaticMarkup(
      <ScopeReview agents={agents} before={{ story: "manage", review: "view" }} levels={{ story: "view" }} />,
    );
    expect(markup).toContain(`Story assistant · ${view}<span`);
    expect(markup).toContain(`${previously} ${manage}`);
    expect(markup).toContain(`Review assistant · ${noAccess}<span`);
    expect(markup).toContain(`${previously} ${view}`);
    expect(markup).not.toContain("New assistant");
  });

  it("shows access closing and offers a refresh after a conflict", () => {
    prefs.set({ ...original, language });
    const impact = renderToStaticMarkup(
      <ScopeReview agents={agents} before={{ story: "manage" }} levels={{}} />,
    );
    const issue = renderToStaticMarkup(
      <RoleReviewIssue
        stale={false}
        error={new EngineError({ code: "conflict", message: "Changed" })}
        refresh={() => {}}
      />,
    );
    expect(impact).toContain(closed);
    expect(issue).toContain('role="alert"');
    expect(issue).toContain(refresh);
  });
});
