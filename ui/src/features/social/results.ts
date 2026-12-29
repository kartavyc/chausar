import type { PostReading, PostView } from "@/contracts";

export const metrics = [
  "enquiries",
  "visits",
  "saves",
  "shares",
  "replies",
  "reach",
  "views",
  "impressions",
] as const;
export type Metric = (typeof metrics)[number];
export const day = 86_400_000;

// One entry per post and period. Never add successive snapshots of the same counters.
export type Reading = PostReading & {
  days: 1 | 7;
  counts: Record<Metric, number | null>;
};
export type Result = { post: PostView; reading: Reading; ambiguous?: boolean };
export const posted = (p: PostView) => p.state === "done" || p.state === "posted";

export const formats = [
  "feed_photo",
  "feed_video",
  "reel",
  "story",
  "carousel",
  "text",
  "short",
  "video",
] as const;
export const sources = ["analytics", "records", "both"] as const;

export function businessCode(value: string) {
  return (
    typeof value === "string" &&
    value.length <= 32 &&
    /^[a-zऄ-हऽॐक़-ॡॱ-ॿ]/u.test(value) &&
    [...value].every((c) => /^[a-z0-9_-]$/.test(c) || (c >= "ऀ" && c <= "ॣ") || (c >= "ॱ" && c <= "ॿ")) &&
    (value.match(/[0-9]/g)?.length ?? 0) <= 4
  );
}

export function publication(p: PostView) {
  return p.said_posted_at ?? (p.done_how === "the platform accepted it" ? p.done_at : null);
}

export function parseCount(raw: string) {
  const s = raw.trim();
  if (!s) return null;
  if (!/^(?:\d+|\d{1,3}(?:,\d{3})+|\d{1,2}(?:,\d{2})+,\d{3})$/.test(s)) return NaN;
  const value = Number(s.replaceAll(",", ""));
  return Number.isSafeInteger(value) ? value : NaN;
}

export function validReading(r: PostReading | null | undefined, p: PostView, now: number): r is Reading {
  return (
    !!r &&
    posted(p) &&
    Number.isSafeInteger(r.published) &&
    r.published > 0 &&
    (r.days === 1 || r.days === 7) &&
    r.published + r.days * day <= now &&
    (publication(p) == null
      ? p.done_how === "found on the account" && r.published <= (p.done_at ?? 0)
      : r.published === publication(p)) &&
    businessCode(r.offer) &&
    formats.includes(r.format) &&
    sources.includes(r.source) &&
    (p.connection_id ? r.account === p.connection_id : businessCode(r.account)) &&
    ["organic", "paid", "mixed"].includes(r.delivery) &&
    (r.tag === "" || businessCode(r.tag)) &&
    !!r.counts &&
    metrics.every((k) => r.counts[k] === null || (Number.isSafeInteger(r.counts[k]) && r.counts[k]! >= 0)) &&
    metrics.some((k) => r.counts[k] !== null) &&
    (!!r.tag.trim() || (r.counts.visits === null && r.counts.enquiries === null))
  );
}

export function matchingPosts(current: Result, results: Result[]) {
  const { post, reading: r } = current;
  if (r.delivery === "mixed") return [];
  return results
    .filter(
      ({ post: p, reading: other }) =>
        p.id !== post.id &&
        p.workspace_id === post.workspace_id &&
        p.channel === post.channel &&
        p.connection_id === post.connection_id &&
        p.about_id === post.about_id &&
        p.ad === post.ad &&
        r.account === other.account &&
        r.format === other.format &&
        r.offer === other.offer &&
        r.delivery === other.delivery &&
        r.days === other.days &&
        other.published < r.published &&
        other.published >= r.published - 90 * day,
    )
    .sort((a, b) => b.reading.published - a.reading.published)
    .slice(0, 5);
}

// A reused tag cannot identify a single post. Keep the owner's numbers for inspection only.
export function ambiguousTags(results: Result[]) {
  const tags = new Set<string>();
  const repeated = new Set<string>();
  for (const { reading, ambiguous } of results) {
    if (!reading.tag) continue;
    if (ambiguous || tags.has(reading.tag)) repeated.add(reading.tag);
    tags.add(reading.tag);
  }
  return repeated;
}

export type RateMetric = "saves" | "visits";
export function rate(r: Reading, metric: RateMetric) {
  const { reach } = r.counts,
    n = r.counts[metric];
  return reach && n !== null ? n / reach : null;
}

// Review prompts only. Use a median of per-post rates, never a ratio of unrelated totals.
export function baseline(current: Reading, previous: Reading[], metric: RateMetric, ambiguous: Set<string>) {
  const cohort = [current, ...previous];
  if (
    previous.length !== 5 ||
    cohort.some(
      (r) =>
        (r.counts.reach ?? 0) < 200 ||
        rate(r, metric) === null ||
        (metric === "visits" && ambiguous.has(r.tag)),
    )
  )
    return null;
  return previous.map((r) => rate(r, metric)!).sort((a, b) => a - b)[2]!;
}

// A count can lead only if every post reports that measure and the lead is unique.
export function highest(rows: Result[], metric: Metric, ambiguous: Set<string>) {
  let top: Result | undefined;
  let tied = false;
  if (rows.length < 2) return;
  for (const row of rows) {
    const n = row.reading.counts[metric];
    if (n === null || ((metric === "enquiries" || metric === "visits") && ambiguous.has(row.reading.tag)))
      return;
    if (!top || n > top.reading.counts[metric]!) {
      top = row;
      tied = false;
    } else if (n === top.reading.counts[metric]) tied = true;
  }
  return tied ? undefined : top;
}
