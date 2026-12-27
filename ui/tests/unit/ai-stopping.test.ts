import { describe, expect, it } from "vitest";
import { removeWords, stopWords } from "@/features/ai/stopping";
import { hi } from "@/features/ai/hi";

const midway =
  "Work in progress stops. If no tool has run, it can continue with a backup account you listed.";

describe("before an AI account is taken out of use", () => {
  it("says what happens to work in progress, whichever way it goes", () => {
    for (const words of [stopWords({ kind: "program" }), stopWords({ kind: "api" }), removeWords()])
      expect(words.endsWith(` ${midway}`)).toBe(true);
    expect(stopWords({ kind: "api" })).toContain("Its key is deleted.");
    expect(stopWords({ kind: "program" })).not.toContain("key");
  });
  it("can be read in Hindi", () => {
    expect(hi[midway as keyof typeof hi]).toBeTruthy();
  });
});
