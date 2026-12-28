import { afterEach, describe, expect, it, vi } from "vitest";
import { ours } from "@/features/market/catalog-hi";
import { skillFolders, skillImportGuidance } from "@/features/market/skill-file";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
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
  it("localises the review queue, feedback form and stale resubmission error", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(t("Review queue")).toBe("समीक्षा कतार");
    expect(t("Submitted by {workspace}", { workspace: "Pine workshop" })).toBe("Pine workshop ने भेजा");
    expect(t("Reason for changes")).toBe("बदलाव माँगने की वजह");
    expect(said("Edit the rejected version before submitting it again.")).toBe(
      "अस्वीकृत संस्करण दोबारा भेजने से पहले उसमें बदलाव करें।",
    );
  });
  it("localises text resource selection and pack guidance", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    const guidance = skillImportGuidance();
    expect(guidance).toMatch(/YAML.*HTML.*SVG.*\.snippet.*स्क्रिप्ट.*टेक्स्ट के रूप में जाँचें/);
    expect(guidance).toMatch(/PNG.*WebP.*बेसलाइन JPEG.*200 KB/);
    expect(guidance).toContain("निजी फ़ाइलें और साइन इन की जानकारी शामिल न करें।");

    const arrayBuffer = vi.fn(async () => new ArrayBuffer(0));
    const files = ["pack/example/SKILL.md", "pack/shared.exe"].map((path) => ({
      name: path.split("/").at(-1)!,
      size: 0,
      type: "",
      webkitRelativePath: path,
      arrayBuffer,
    }));
    expect(() => skillFolders(files)).toThrow(/साझा फ़ाइलों के लिए मान्य टेक्स्ट.*PNG.*WebP.*JPEG/);
    expect(arrayBuffer).not.toHaveBeenCalled();
  });
  it("localises the agent template choices and what recipients get", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(t("Skills to include")).toBe("शामिल करने के लिए हुनर");
    expect(t("Routines to include")).toBe("शामिल करने के लिए नियमित काम");
    expect(t("Recipients receive drafts to review and accept.")).toMatch(/मसौदे.*स्वीकार/);
    expect(t("Recipients receive these routines paused.")).toMatch(/रुके रहेंगे/);
    expect(t("Choose up to {count}.", { count: 32 })).toBe("ज़्यादा से ज़्यादा 32 चुनें।");
  });
});
