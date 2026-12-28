import { afterEach, describe, expect, it } from "vitest";
import { ours } from "@/features/market/catalog-hi";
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
    expect(
      t(
        "Review YAML, HTML, SVG, templates and .snippet files as text. Still PNG, WebP or baseline JPEG images can be up to 200 KB each. Leave out scripts, private files and sign-in details.",
      ),
    ).toMatch(/सहायक फ़ाइलों को टेक्स्ट.*PNG.*WebP.*JPEG/);
    expect(
      t(
        "Choose one skill folder or a pack with one folder per skill. Shared files can be supported text files, PNGs, WebPs or baseline JPEGs.",
      ),
    ).toMatch(/साझा फ़ाइलों के लिए मान्य टेक्स्ट.*PNG.*WebP.*JPEG/);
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
