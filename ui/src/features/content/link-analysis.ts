import { t } from "@/i18n";
import { bounded, csvRows, pageLimit, sitemapPages } from "./link-import";

export type SearchPage = {
  url: string;
  clicks: number | null;
  impressions: number | null;
  position: number | null;
};
type Link = { from: string; to: string; position: string };
export type Site = { pages: SearchPage[]; links: Link[]; dropped: number };

// No fetches or invented base URLs. Preserve case, trailing slashes and
// functional parameters. Ignore fragments and known campaign tracking.
function address(raw: string | undefined) {
  if (!raw || raw.length > 2048 || !/^https?:\/\/[^/\s?#]/i.test(raw) || /[\s\\<>"\p{Cc}\p{Cf}]/u.test(raw))
    return;
  try {
    const url = new URL(raw);
    if (!url.hostname || url.username || url.password || url.href.length > 2048) return;
    if (/[\p{Cc}\p{Cf}]/u.test(decodeURIComponent(url.pathname + url.search))) return;
    url.hash = "";
    if (!url.search) return url;
    // Keep the spelling of functional parameters. Repeatedly deleting tracking
    // keys would re-encode every field each time and change spaces and tildes.
    const fields = url.search.slice(1).split("&");
    if (fields.length > 64) return;
    const keep: string[] = [];
    for (const field of fields) {
      const key = decodeURIComponent(field.split("=", 1)[0] ?? "");
      if (
        /token|credential|password|secret|session|^(?:api[_-]?key|key|sig|signature|code|auth|jwt|sid|email)$/i.test(
          key,
        )
      )
        return;
      if (!/^(utm_|gclid$|fbclid$|msclkid$)/i.test(key)) keep.push(field);
    }
    if (keep.length !== fields.length) url.search = keep.join("&");
    return url;
  } catch {
    return;
  }
}

function metric(value: string | undefined, decimal = false) {
  if (!value || /^(?:-|—|n\/a)$/i.test(value)) return null;
  if (value.length > 32 || !(decimal ? /^\d+(?:[.,]\d+)?$/ : /^(?:\d+|\d{1,3}(?:[, ]\d{3})+)$/).test(value))
    return NaN;
  const n = Number(decimal ? value.replace(",", ".") : value.replace(/[, ]/g, ""));
  return n <= Number.MAX_SAFE_INTEGER && (!decimal || n > 0) ? n : NaN;
}

export function parseSite(input: { pages: string; sitemap: string; links: string }): Site {
  const pages = bounded(input.pages),
    sitemap = bounded(input.sitemap),
    links = bounded(input.links);
  const inventory = new Map<string, SearchPage>();
  let dropped = 0,
    origin = "";
  function add(
    url: URL | undefined,
    clicks: number | null = null,
    impressions: number | null = null,
    position: number | null = null,
  ) {
    if (!url || (origin && url.origin !== origin) || [clicks, impressions, position].some(Number.isNaN)) {
      dropped++;
      return;
    }
    if (inventory.has(url.href)) {
      // A matching sitemap row is expected. Never double count a CSV row.
      if (clicks !== null || impressions !== null || position !== null) dropped++;
      return;
    }
    origin = url.origin;
    pageLimit(inventory.size + 1);
    inventory.set(url.href, { url: url.href, clicks, impressions, position });
  }
  if (pages) {
    const { column, records, width } = csvRows(pages, 10_000);
    const page = column("top pages", "page", "url", "pages", "landing page", "address");
    const clicks = column("clicks", "total clicks"),
      impressions = column("impressions", "total impressions"),
      position = column("position", "average position", "avg. position");
    if (page < 0 || clicks < 0 || impressions < 0 || column("query", "top queries", "date") >= 0)
      throw new Error(
        t("Export the Pages table from Search Console with page, clicks and impressions columns."),
      );
    for (const row of records) {
      if (row.length !== width) {
        dropped++;
        continue;
      }
      add(address(row[page]), metric(row[clicks]), metric(row[impressions]), metric(row[position], true));
    }
    if (!inventory.size)
      throw new Error(t("No usable pages. Check the web addresses and numbers in your Pages export."));
  }
  if (sitemap) {
    for (const raw of sitemapPages(sitemap)) add(address(raw));
    if (!inventory.size)
      throw new Error(
        t("No usable pages. Include complete web addresses starting with https:// or http://."),
      );
  }
  const edges = new Map<string, Link>();
  if (links) {
    const { column, records, width } = csvRows(links, 50_000);
    const source = column("source", "from", "source url"),
      destination = column("destination", "to", "target", "destination url", "target url");
    const type = column("type", "link type"),
      location = column("link position", "position", "placement");
    if (source < 0 || destination < 0)
      throw new Error(
        t(
          "Export Inlinks with source and destination columns. Include link position to distinguish menus from body text.",
        ),
      );
    for (const row of records) {
      if (row.length !== width || (type >= 0 && !/^(?:hyperlink|a|link)$/i.test(row[type] ?? ""))) {
        dropped++;
        continue;
      }
      const from = address(row[source])?.href,
        to = address(row[destination])?.href;
      if (!from || !to || from === to || !inventory.has(from) || !inventory.has(to)) {
        dropped++;
        continue;
      }
      const key = from + "\n" + to;
      const position = (row[location] ?? "").toLowerCase();
      // A body link always wins over a menu link, in either row order.
      // With no reliable position assume a link already exists.
      const original = edges.get(key);
      if (original) {
        dropped++;
        if (!navigation(original.position) || navigation(position)) continue;
      }
      edges.set(key, {
        from,
        to,
        position: navigation(position) || /^(content|body|main|main content)$/.test(position) ? position : "",
      });
    }
  }
  return { pages: [...inventory.values()], links: [...edges.values()], dropped };
}

function navigation(position: string) {
  return /^(?:nav|navigation|menu|sidebar|aside|header|footer|breadcrumb|breadcrumbs)$/i.test(position);
}

const generic = new Set(
  "www com html htm php asp aspx index home page pages blog posts post articles article category categories tag tags news and for the from with how what your you our are about this that guide guides".split(
    " ",
  ),
);
function words(url: URL) {
  const path = decodeURIComponent(url.pathname).toLowerCase().normalize("NFC");
  return new Set(
    (path.match(/[\p{L}\p{M}\p{N}]+/gu) ?? []).filter(
      (w) => w.length >= 2 && w.length <= 50 && !generic.has(w) && /\p{L}/u.test(w),
    ),
  );
}

export function opportunities(site: Site, target: string) {
  const page = site.pages.find((p) => p.url === target);
  const dest = address(target);
  if (!page || !dest) return [];
  const terms = words(dest);
  const root = dest.pathname === "/" && !dest.search;
  if (!terms.size && !root) return [];
  const inbound = new Map<string, boolean>();
  for (const link of site.links)
    if (link.to === target)
      inbound.set(link.from, inbound.get(link.from) !== false && navigation(link.position));
  const candidates: { source: SearchPage; target: SearchPage; terms: string[]; navigationOnly: boolean }[] =
    [];
  for (const source of site.pages) {
    if (source.url === target || inbound.get(source.url) === false) continue;
    const url = address(source.url);
    if (!url || url.origin !== dest.origin) continue;
    const common = [...words(url)].filter((word) => terms.has(word));
    // A home page has no terms. Suggest only pages with real traffic data.
    if (!common.length && !(root && ((source.clicks ?? 0) > 0 || (source.impressions ?? 0) > 0))) continue;
    candidates.push({
      source,
      target: page,
      terms: common,
      navigationOnly: inbound.get(source.url) === true,
    });
  }
  return candidates
    .sort(
      (a, b) =>
        b.terms.length - a.terms.length ||
        (b.source.clicks ?? -1) - (a.source.clicks ?? -1) ||
        (b.source.impressions ?? -1) - (a.source.impressions ?? -1) ||
        (a.source.url < b.source.url ? -1 : a.source.url > b.source.url ? 1 : 0),
    )
    .slice(0, 200);
}
