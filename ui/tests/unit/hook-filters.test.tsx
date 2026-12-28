import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import { HookFilters } from "@/features/workflows/hook-filters";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

it("explains the signing choices and keeps GitHub field names usable in both languages", () => {
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <HookFilters rules={[{ path: "branch", equals: "main" }]} change={() => {}} />,
    );
    expect(html).toContain(language === "hi" ? "हर बार हस्ताक्षर करके" : "Signs each call");
    expect(html).toContain(language === "hi" ? "सामग्री पर हस्ताक्षर करके" : "Signs the content");
    for (const field of [
      "webhook-id",
      "webhook-timestamp",
      "webhook-signature",
      "repository",
      "pull_request",
      "workflow_run",
      "result",
      "failure",
    ]) {
      expect(html).toContain(field);
    }
  }
});
