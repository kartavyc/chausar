import { afterEach, describe, expect, it } from "vitest";
import { optionLabel } from "@/features/market/words";
import { prefs } from "@/kit/prefs";

describe("a playbook's choices", () => {
  afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));
  it("read as words, never as the codes the playbook keeps", () => {
    expect(["full", "by_days", "none", "igst", "cgst_sgst", "monday"].map(optionLabel)).toEqual([
      "Full month",
      "By days",
      "None",
      "IGST",
      "CGST and SGST",
      "Monday",
    ]);
    expect(optionLabel("courtyard")).toBe("Courtyard");
    expect(optionLabel("some_new_choice")).toBe("Some new choice");
  });
  it("in Hindi too", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(optionLabel("by_days")).toBe("दिनों के हिसाब से");
    expect(optionLabel("friday")).toBe("शुक्रवार");
  });
});
