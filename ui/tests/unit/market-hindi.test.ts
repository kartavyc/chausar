import { afterEach, describe, expect, it } from "vitest";
import { ours } from "@/features/market/catalog-hi";
import { prefs } from "@/kit/prefs";

describe("the marketplace's own words", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));
  it("read in Hindi when Chausar made them, and as written otherwise", () => {
    expect(ours(true, "Bookkeeper")).toBe("Bookkeeper");
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(ours(true, "Bookkeeper")).toBe("मुनीम");
    expect(ours(true, "Overdue invoice follow-up desk")).toBe("बकाया बिल वसूली डेस्क");
    expect(ours(false, "Bookkeeper")).toBe("Bookkeeper");
  });
});
