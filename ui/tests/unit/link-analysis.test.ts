import { expect, test } from "vitest";
import { opportunities, parseSite } from "@/features/content/link-analysis";
const base = "https://store.example/";
const target = base + "invoice-software";
const pages = "Top pages,Clicks,Impressions,CTR,Position";
const parse = (sitemap = "", links = "", table = "") => parseSite({ pages: table, sitemap, links });
const links = "Type,Source,Destination,Anchor,Link Position";
const sources = [target, base + "invoice-list", base + "payment-terms", base + "invoice-template"];

test("joins GSC and sitemap by absolute URL without adding duplicate counts or inventing missing traffic", () => {
  const result = parse(
    sources.join("\n"),
    "",
    [
      "\ufeff" + pages,
      '"https://STORE.example:443/invoice-software?utm_source=mail#intro",0,"1,230",0%,12.3',
      target + ",5,777,0.65%,1.5",
      base + "payment-terms,,,—,—",
      base + "wrong,1x,300,,7",
    ].join("\r\n"),
  );
  expect(result.pages).toHaveLength(4);
  expect(result.pages[0]).toEqual({ url: target, clicks: 0, impressions: 1230, position: 12.3 });
  expect(result.dropped).toBe(2);
  for (const p of result.pages.slice(1))
    expect(p).toMatchObject({ clicks: null, impressions: null, position: null });
});

test("supports page URL columns and semicolon or tab separated exports with decimal comma", () => {
  for (const sep of [";", "\t"]) {
    const input = ["Page;Impressions;Clicks;Average position", target + ";10;2;1,5"]
      .join("\r\n")
      .replaceAll(";", sep);
    expect(parse("", "", input).pages).toEqual([{ url: target, clicks: 2, impressions: 10, position: 1.5 }]);
  }
});

test("reads XML locations only at page level, decoding entities without loading embedded resources", () => {
  const xml = `<?xml version="1.0" encoding="UTF-8"?>
 <s:urlset xmlns:s="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:image="https://example.invalid">
 <!-- <loc>https://outside.example/</loc> -->
 <s:url><s:loc>https://store.example/invoice-software</s:loc>
 <image:loc>https://store.example/cover.png</image:loc><image:image><image:loc>https://store.example/logo.png</image:loc></image:image></s:url>
 <s:url><s:loc>https://store.example/invoice?a=1&amp;b=&#50;</s:loc></s:url>
 <s:url><s:loc><![CDATA[https://store.example/invoice?item=1&size=m]]></s:loc></s:url>
 </s:urlset>`;
  expect(parse(xml).pages.map((p) => p.url)).toEqual([
    target,
    base + "invoice?a=1&b=2",
    base + "invoice?item=1&size=m",
  ]);
});

test("keeps same-origin pages and real paths, strips fragments and rejects unsafe or malformed addresses", () => {
  const bad = [
    "javascript:alert(0)",
    "data:text/plain,hi",
    "file:///invoice",
    "/invoice",
    "https://elsewhere.example/invoice",
    "http://store.example/invoice",
    "https://u:p@store.example/invoice",
    base + "invoice?%74oken=value",
    base + "%00",
    base + "%zz",
    base + "%E2%80%AE",
    base + "x".repeat(2049),
  ];
  const safe = [target, target + "/", target + "?lang=hi", base + "Invoice-software"];
  const result = parse([...safe, target + "#more", ...bad].join("\n"));
  expect(result.pages.map((p) => p.url)).toEqual(safe);
  expect(result.dropped).toBeGreaterThanOrEqual(bad.length);
});

test("prioritises a shared subject, then measured clicks and impressions, with a stable tie-break", () => {
  const site = parse(
    base + "invoice-missing",
    "",
    [
      pages,
      target + ",1,2,,1",
      base + "invoice-software-training,1,2,,5",
      base + "invoice-top,8,9,,2",
      base + "invoice-b,7,90,,1",
      base + "invoice-a,7,90,,1",
      base + "invoice-low,7,9,,1",
      base + "holiday,800,900,,2",
    ].join("\n"),
  );
  const rows = opportunities(site, target);
  expect(rows.map((r) => r.source.url.slice(base.length))).toEqual([
    "invoice-software-training",
    "invoice-top",
    "invoice-a",
    "invoice-b",
    "invoice-low",
    "invoice-missing",
  ]);
  expect(rows[0]?.terms).toEqual(["invoice", "software"]);
  expect(rows.every((r) => r.target === site.pages[0])).toBe(true);
  expect(opportunities(site, base + "invoice-not-in-file")).toEqual([]);
  expect(opportunities(site, base + "holiday")).toEqual([]);
});

test("distinguishes actual body links, page chrome and non-hyperlink resources, ignoring quoted newlines", () => {
  const site = parse(
    sources.join("\n"),
    [
      links,
      `Hyperlink,${sources[1]},${target}#pricing,"See, ""pricing""\nnow",Navigation`,
      `Hyperlink,${sources[3]},${target},Invoice,Content`,
      `Hyperlink,${sources[3]},${target},Invoice,Footer`,
      `JavaScript,${sources[1]},${target},Script,Content`,
      `Canonical,${sources[1]},${target},No,Content`,
      `Hyperlink,${target},${target},Self,Content`,
      `Hyperlink,${target},https://outside.example/,External,Footer`,
    ].join("\r\n"),
  );
  expect(site.links).toEqual([
    { from: sources[1], to: target, position: "navigation" },
    { from: sources[3], to: target, position: "content" },
  ]);
  expect(opportunities(site, target)).toMatchObject([{ source: { url: sources[1] }, navigationOnly: true }]);
});

test("an existing body or unclassified hyperlink always blocks a duplicate regardless of source order", () => {
  for (const pre of ["Menu", "Sidebar", "Footer", "Header"]) {
    const edges = `From,To,Position\n${sources[1]},${target},${pre}\n${sources[1]},${target},Body\n${sources[3]},${target},Other`;
    expect(opportunities(parse(sources.join("\n"), edges), target)).toHaveLength(0);
  }
  const noPosition = `From,To\n${sources[1]},${target}`;
  expect(opportunities(parse(sources.join("\n"), noPosition), target).map((r) => r.source.url)).toEqual([
    sources[3],
  ]);
});

test("recognises Unicode path terms including Hindi and keeps links directional", () => {
  const to = base + "कला-कक्षा",
    from = base + "कला-अध्ययन";
  const site = parse(to + "\n" + from, `From,To\n${to},${from}`);
  expect(opportunities(site, new URL(to).href)[0]?.terms).toEqual(["कला"]);
  expect(opportunities(site, new URL(from).href)).toHaveLength(0);
});

test("homepages without path words only receive proposals supported by observations", () => {
  const site = parse(base + "\n" + base + "unknown", "", pages + "\n" + target + ",0,32,,1");
  expect(opportunities(site, base)).toMatchObject([{ source: { url: target }, terms: [] }]);
  expect(parse()).toEqual({ pages: [], links: [], dropped: 0 });
});

test("malformed CSV and incorrect report groupings fail without echoing private content", () => {
  for (const input of [
    pages + '\n"sensitive',
    pages + '\n"a"b,1,2,,1',
    "Query,Clicks,Impressions",
    "Page,Clicks,Clicks,Impressions",
    "Page,Query,Clicks,Impressions",
    "Page,Clicks,Impressions\nmissing,-1,3",
  ]) {
    expect(() => parse("", "", input)).toThrow(/^(?!.*sensitive).+/);
  }
  expect(() => parse(target, "Destination,Anchor")).toThrow();
  expect(() => parse(target, "\0")).toThrow();
});

test("rejects malformed XML, indexes and entity declarations", () => {
  for (const input of [
    "<urlset><url><loc>" + target + "</loc>",
    "<sitemapindex><sitemap><loc>" + target + "</loc></sitemap></sitemapindex>",
    "<!DOCTYPE urlset><urlset><url><loc>" + target + "</loc></url></urlset>",
    "<urlset><url><loc>" + target + "&unknown;</loc></url></urlset>",
    "<urlset><url><loc>" + target + "</loc></wrong></urlset>",
  ])
    expect(() => parse(input)).toThrow();
});

test("caps input bytes, shape, row counts and returned opportunities", () => {
  expect(() => parse("अ".repeat(3_000_000))).toThrow(/8 MB/);
  expect(() => parse((base + "invoice\n").repeat(10001))).toThrow();
  expect(() => parse(target, "From,To\n" + "a,b\n".repeat(50001))).toThrow();
  expect(() => parse(target, "From,To," + ",".repeat(250))).toThrow();
  expect(() => parse(target, "From,To\n" + "a".repeat(65537))).toThrow();
  const list = Array.from({ length: 301 }, (_, i) => base + "invoice-" + i);
  expect(opportunities(parse([target, ...list].join("\n")), target)).toHaveLength(200);
});

test("campaign cleanup preserves functional query encoding and rejects oversized query fanout", () => {
  const item = target + "?option=A%20B&view=~grid";
  const page = parse(
    [item + "&utm_campaign=renewal", item, target + "?" + "utm_id=1&".repeat(90)].join("\n"),
  );
  expect(page.pages.map((p) => p.url)).toEqual([item]);
});

test("ambiguous XML page locations cannot silently mix a second site into the inventory", () => {
  const xml = "<urlset><url><loc>" + target + "</loc><loc>" + base + "</loc></url></urlset>";
  expect(() => parse(xml)).toThrow(/sitemap/);
});
