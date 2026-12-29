import { t } from "@/i18n";
import { bounded, csvRows } from "../link-import";

// Store structural labels only. No original text, media or URLs enter the brief.
export const parts = ["hook", "promise", "sequence", "proof", "turn", "response"] as const;
export type Part = (typeof parts)[number];
export const names = {
  hook: "Hook",
  promise: "Promise",
  sequence: "Story sequence",
  proof: "Proof",
  turn: "Story turn",
  response: "Response",
};
const missing = { unknown: "Couldn’t check", absent: "Absent" };
export const tags: Record<Part, Record<string, string>> = {
  hook: {
    question: "Question",
    result: "Result first",
    problem: "Customer problem",
    scene: "Opening scene",
    ...missing,
  },
  promise: { answer: "An answer", steps: "A method", benefit: "A specific benefit", ...missing },
  sequence: {
    steps: "Ordered steps",
    contrast: "Before and after",
    story: "A short story",
    demo: "Demonstration first",
    ...missing,
  },
  proof: {
    demonstration: "Shown in action",
    numbers: "Figures shown",
    testimony: "Customer account",
    claim: "Claim alone",
    ...missing,
  },
  turn: { reveal: "New detail", correction: "Common mistake", tradeoff: "Trade-off", ...missing },
  response: {
    reply: "Ask for a reply",
    save: "Ask to save",
    visit: "Invite a visit",
    book: "Invite a booking",
    buy: "Ask for an order",
    ...missing,
  },
};
export const metrics: Record<string, string> = {
  views: "Platform views",
  saves: "Saves",
  replies: "Replies",
  clicks: "Link clicks",
  inquiries: "Qualified inquiries",
  bookings: "Bookings",
  sales: "Settled sales",
};
export const deliveries: Record<string, string> = {
  organic: "Ordinary organic post",
  paid: "Paid or boosted",
  exceptional: "Giveaway or unusual event",
  unknown: "Promotion unknown",
};
export const platforms: Record<string, string> = {
  instagram: "Instagram",
  youtube: "YouTube",
  linkedin: "LinkedIn",
  x: "X",
  facebook: "Facebook",
  whatsapp: "WhatsApp",
  tiktok: "TikTok",
};
const required = [
  "account",
  "platform",
  "series",
  "post",
  "date",
  "hours",
  "objective",
  "count",
  "delivery",
] as const;
export const columns = [...required, ...parts];
export type Observation = Record<(typeof columns)[number], string>;
export const maxPosts = 500;
export const maxBytes = 1024 * 1024;
export const blank: Observation = {
  account: "",
  platform: "",
  series: "",
  post: "",
  date: "",
  hours: "",
  objective: "",
  count: "",
  delivery: "unknown",
  hook: "unknown",
  promise: "unknown",
  sequence: "unknown",
  proof: "unknown",
  turn: "unknown",
  response: "unknown",
};

export function clean(s: string) {
  return s.normalize("NFC").trim().replace(/\s+/gu, " ").toLowerCase();
}
function account(o: Observation) {
  return clean(o.account).replace(/^@\s*/, "");
}
export function identity(o: Observation) {
  return JSON.stringify([o.platform, account(o), clean(o.post)]);
}
export function group(o: Observation) {
  return JSON.stringify([o.platform, account(o), clean(o.series), o.hours, o.objective]);
}
export function problem(o: Observation) {
  if (
    !o ||
    !columns.every(
      (k) => typeof o[k] === "string" && o[k].trim() && o[k].length <= 80 && !/[\p{Cc}\p{Cf}]/u.test(o[k]),
    )
  )
    return t("Fill each field using up to 80 characters. Use a short post ID.");
  if (!account(o) || [o.account, o.post, o.series].some((v) => /[:/?#\\]/.test(v)))
    return t("Use a handle, series name and short post ID without links.");
  if (
    !Object.hasOwn(platforms, o.platform) ||
    !Object.hasOwn(metrics, o.objective) ||
    !Object.hasOwn(deliveries, o.delivery) ||
    !parts.every((k) => Object.hasOwn(tags[k], o[k]))
  )
    return t("Check the platform, objective, delivery and six labels against the list.");
  if (!/^[1-9]\d{0,3}$/.test(o.hours) || !/^(0|[1-9]\d{0,11})$/.test(o.count))
    return t("Enter 1 to 9999 whole hours and a count of up to 12 digits. Leave out commas.");
  const date = Date.parse(o.date);
  if (
    !/^\d{4}-\d\d-\d\d$/.test(o.date) ||
    !Number.isFinite(date) ||
    new Date(date).toISOString().slice(0, 10) !== o.date
  )
    return t("Use a valid posting date in YYYY-MM-DD format.");
  // Without a time or zone allow for the earliest local midnight (UTC+14).
  if (date + (Number(o.hours) - 14) * 3600000 > Date.now())
    return t("The measurement period has not ended yet. Check the date and hours.");
  return null;
}

export function importPosts(source: string, previous: Observation[]) {
  if (source.length > maxBytes || new TextEncoder().encode(source).length > maxBytes)
    throw new Error(t("Use a CSV file up to 1 MB."));
  const { column, records, width } = csvRows(bounded(source), maxPosts + 1);
  const indexes = new Map(columns.map((k) => [k, column(k)]));
  if (required.some((k) => indexes.get(k)! < 0))
    throw new Error(t("Include the first nine headings from the template."));
  const seen = new Set(previous.map(identity));
  const added: Observation[] = [];
  for (const row of records) {
    if (previous.length + added.length >= maxPosts) throw new Error(t("Keep up to 500 posts in this study."));
    const o = { ...blank };
    for (const k of columns) {
      const cell = row[indexes.get(k)!];
      if (cell) o[k] = ["account", "series", "post", "date"].includes(k) ? cell : cell.toLowerCase();
    }
    const reason =
      row.length !== width
        ? t("Check the number of columns.")
        : (problem(o) ??
          (seen.has(identity(o)) &&
            t("This account already has that post ID. Edit the saved post instead.")));
    if (reason)
      throw new Error(t("Row {row}. {reason} Nothing was added.", { row: added.length + 2, reason }));
    seen.add(identity(o));
    added.push(o);
  }
  if (!added.length) throw new Error(t("Add at least one row below the headings."));
  return added;
}
