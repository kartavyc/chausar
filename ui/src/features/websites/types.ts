/** What the website screens share: shapes the contracts leave open, and the words for codes. */
import type {
  Changes,
  SiteFinding,
  SitePublication,
  Listing,
  Room,
  SiteBody,
  SiteStage,
  SiteView,
  SiteStyle,
  VersionSummary,
} from "@/contracts";
import { t } from "@/i18n";
import type { StateWords } from "@/kit";

export const TOPICS = ["sites", "content"];

/** `sites.list` */
export type SiteRow = {
  id: string;
  title: string;
  state: SiteStage;
  style: SiteStyle;
  listings: number;
  latest: VersionSummary | null;
  updated_at: number;
};
/** `sites.build` */
export type Built = { version: VersionSummary; findings: SiteFinding[] };
/** `sites.handovers` */
export type HandoverRow = {
  id: string;
  n: number;
  zip_size: number;
  folder: string | null;
  zip_path: string | null;
  changes: Changes;
  by: string;
  created_at: number;
  zip_kept: boolean;
};
/** `SiteView.held` */
export type Held = { id: string; title: string; why: "no_registration" | "not_checked" };
/** `SitePublication.hosting`: measured on the computer that runs Chausar, told only to its owner. */
export type Hosting = { sites: number; bytes: number; disk_free?: number | null; room: boolean };
/** `sites.download` */
export type Zip = { name: string; size: number; base64: string };

export const stageWords: StateWords = {
  draft: ["quiet", "Not ready"],
  ready: ["needs", "Ready to hand over"],
  delivered: ["done", "Handed over"],
  archived: ["quiet", "Put away"],
};

export const STYLES: { value: SiteStyle; name: string; about: string }[] = [
  { value: "plain", name: "Plain", about: "Clean rows on white. For a broker with many listings." },
  { value: "ledger", name: "Ledger", about: "Serif headings on warm paper. For an established firm." },
  {
    value: "courtyard",
    name: "Courtyard",
    about: "Soft, with big photos. For family homes and new launches.",
  },
  { value: "tower", name: "Tower", about: "Dark, with large type. For one premium project." },
];
export const styleName = (s: SiteStyle | undefined) => t(STYLES.find((x) => x.value === s)?.name ?? "Plain");

export const ROOMS: Room[] = [
  "exterior",
  "living_room",
  "bedroom",
  "kitchen",
  "bathroom",
  "balcony",
  "view",
  "amenity",
  "entrance",
  "plot",
  "other",
];
const roomWords: Record<Room, string> = {
  exterior: "Outside",
  living_room: "Living room",
  bedroom: "Bedroom",
  kitchen: "Kitchen",
  bathroom: "Bathroom",
  balcony: "Balcony",
  view: "View from the property",
  amenity: "Amenity",
  entrance: "Entrance",
  plot: "Plot",
  other: "Other",
};
export const roomName = (r: Room | undefined) => t(roomWords[r ?? "other"]);

export const langName = (l: string) => (l === "hi" ? t("Hindi") : t("English"));

/** A listing as people say it: project, configuration and place. */
export function listingName(l: Listing): string {
  return [l.project, l.configuration, l.locality].filter(Boolean).join(", ") || (l.id ?? "");
}

/** What a text is, in words, from its key. */
export function textName(key: string, body: SiteBody): string {
  const fixed: Record<string, string> = {
    "home.headline": "Headline on the home page",
    "home.intro": "Introduction on the home page",
    "about.body": "About the business",
    "form.consent": "Consent line on the form",
    "privacy.body": "Privacy notice",
    "contact.note": "Note on the contact page",
  };
  if (fixed[key]) return t(fixed[key]);
  const listing = /^listing\.(.+)\.description$/.exec(key)?.[1];
  if (listing) {
    const l = body.listings?.find((x) => x.id === listing);
    return t("Description of {listing}", { listing: l ? listingName(l) : listing });
  }
  const claim = /^claim\.(.+)$/.exec(key)?.[1];
  if (claim) {
    const c = body.claims?.find((x) => x.id === claim);
    return c?.by ? t("What {who} said", { who: c.by }) : t("Claim {id}", { id: claim });
  }
  return key;
}

/** Who wrote or changed something, from the engine's `by`. */
export function whoWrote(by: string): string {
  if (by === "chausar") return t("First draft by Chausar");
  if (by === "owner") return t("By you");
  if (by.startsWith("agent:")) return t("By an agent");
  if (by.startsWith("person:")) return t("By a teammate");
  return t("By Chausar");
}

/** The record or approved words differ from the newest version's (`SiteView.changed`). */
export function changedSinceBuild(v: SiteView): boolean {
  // Until contracts.ts carries `changed`, an engine without it is read by the times.
  const said = (v as SiteView & { changed?: boolean }).changed;
  if (said !== undefined) return said;
  const built = v.latest?.created_at ?? 0;
  return !v.latest || v.site.updated_at > built || v.texts.some((x) => x.updated_at > built);
}

/** What published websites take up, when the engine says it. */
export function hostingOf(p: SitePublication): Hosting | null {
  // Until contracts.ts carries `hosting`.
  return (p as SitePublication & { hosting?: Hosting | null }).hosting ?? null;
}
