import { afterEach, describe, expect, it } from "vitest";
import { clock, full } from "@/kit/format";
import { prefs } from "@/kit/prefs";

const nine = new Date(2026, 0, 1, 9, 0).getTime();

describe("times of day", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));
  it("in Hindi say the part of the day, so “बजे” can follow and nothing says am", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(clock(nine)).toBe("सुबह 9:00");
    expect(full(nine)).not.toMatch(/am|pm/i);
  });
  it("in English stay as they were", () => {
    prefs.set({ ...prefs.get(), language: "en" });
    expect(clock(nine)).toMatch(/9:00\s?am/i);
  });
});
