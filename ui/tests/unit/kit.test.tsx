import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { initials } from "@/kit/avatar";
import { Progress } from "@/kit/progress";
import { StateLabel } from "@/kit/status";

describe("initials", () => {
  it("takes the first letters of the first two words", () => {
    expect(initials("Asha Traders")).toBe("AT");
    expect(initials("Kaveri")).toBe("K");
    expect(initials("  ")).not.toContain(" ");
  });
  it("keeps a Devanagari letter whole", () => {
    expect(initials("किरण शर्मा")).toBe("किश");
  });
});

describe("state", () => {
  it("always says the state in words", () => {
    for (const s of ["queued", "working", "needs_you", "uncertain", "done", "failed", "something_new"])
      expect(renderToStaticMarkup(<StateLabel state={s} />).replace(/<[^>]+>/g, "")).toMatch(/\w/);
    expect(renderToStaticMarkup(<StateLabel state="something_new" />)).toContain("Something new");
  });
});

describe("progress", () => {
  const html = (p: Parameters<typeof Progress>[0]) => renderToStaticMarkup(<Progress {...p} />);
  it("never shows full before it is", () => {
    expect(html({ value: 999, of: 1000, label: "Goal" })).toContain('aria-valuenow="99"');
  });
  it("stays inside the bar", () => {
    expect(html({ value: 12, soon: 5, of: 10, label: "Goal" })).toContain('aria-valuenow="100"');
    expect(html({ value: 3, of: 0, label: "Goal" })).toContain('aria-valuenow="0"');
  });
});
