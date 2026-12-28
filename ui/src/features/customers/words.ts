import { t } from "@/i18n";
import type { StateWords } from "@/kit";

export const WORDS = {
  active: ["done", "Active"],
  paused: ["quiet", "Paused"],
  churned: ["quiet", "Former customer"],
} satisfies StateWords;

export const LEAD_STATES = {
  new: ["quiet", "New"],
  contacted: ["quiet", "Contacted"],
  qualified: ["quiet", "Qualified"],
  converted: ["done", "Converted"],
  lost: ["quiet", "Lost"],
} satisfies StateWords;

export function leadSource(value: unknown): string {
  switch (value) {
    case "website":
      return t("Website");
    case "referral":
      return t("Referral");
    case "social":
      return t("Social media");
    case "event":
      return t("Event");
    case "outreach":
      return t("Outreach");
    case "marketplace":
      return t("Marketplace");
    case "other":
      return t("Other");
    default:
      return typeof value === "string" && value ? value : t("Source not recorded");
  }
}

export const tagNames = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];

/** A stored number (`+919800000001`) the way people write it: `+91 98000 00001`. Others are left as they are. */
export const phone = (v: string) => {
  const m = /^\+91(\d{5})(\d{5})$/.exec(v);
  return m ? `+91 ${m[1]} ${m[2]}` : v;
};
