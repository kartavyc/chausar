# Website repair handoff

Approved origin https://maplenook.example · Operator Maple Nook site maintainer · Accepted quote MN Quote A · Restore point MN Restore A

Release recorded at 2026-12-16T17:00:00Z UTC under MN Release 001. Baseline captured at 2026-12-16T03:00:00Z UTC. Repeat captured at 2026-12-17T03:00:00Z UTC. Crawl method MN rendered production crawl v1. Robots evidence MN Robots B / MN Robots A. Sitemap evidence MN Sitemap B / MN Sitemap A.

Coverage: 4 routes retested. 9 of 9 approved field edits verified, 0 open.

## Exact page evidence and outcomes

### https://maplenook.example/

Visitors looking for the studio and its services.

Baseline MN SRC B01 / MN HTTP B01 · “&lt;title&gt;Maple Nook Workshop&lt;/title&gt; &lt;h1&gt;Maple Nook Workshop&lt;/h1&gt;”

Repeat MN SRC A01 / MN HTTP A01 · “&lt;title&gt;Maple Nook Workshop&lt;/title&gt; &lt;h1&gt;Maple Nook Workshop&lt;/h1&gt;”

No approved field edits for this route.

### https://maplenook.example/lamp-repair

Visitors who want a quote to repair a table lamp.

Baseline MN SRC B02 / MN HTTP B02 · “&lt;title&gt;Maple Nook Workshop&lt;/title&gt; &lt;meta name="robots" content="noindex"&gt; &lt;link rel="canonical" href="https://maplenook.example/"&gt; &lt;h1&gt;Services&lt;/h1&gt;”

Repeat MN SRC A02 / MN HTTP A02 · “&lt;title&gt;Table lamp repairs in Pune \| Maple Nook&lt;/title&gt; &lt;h1&gt;Table lamp repairs&lt;/h1&gt;”

- P1 meta\_noindex · **Verified**. Before “yes”. Approved “no”. Observed “no”.
- P2 canonical · **Verified**. Before “https://maplenook.example/”. Approved “https://maplenook.example/lamp-repair”. Observed “https://maplenook.example/lamp-repair”.
- P2 in\_sitemap · **Verified**. Before “no”. Approved “yes”. Observed “yes”.
- P3 title · **Verified**. Before “Maple Nook Workshop”. Approved “Table lamp repairs in Pune \| Maple Nook”. Observed “Table lamp repairs in Pune \| Maple Nook”.
- P3 description · **Verified**. Before “\(absent\)”. Approved “Bring your table lamp for a wiring and switch assessment in Pune.”. Observed “Bring your table lamp for a wiring and switch assessment in Pune.”.
- P3 h1 · **Verified**. Before “Services”. Approved “Table lamp repairs”. Observed “Table lamp repairs”.

### https://maplenook.example/repair

Visitors following a bookmark from before the rebuild.

Baseline MN SRC B03 / MN HTTP B03 · “HTTP/1.1 404 Not Found; old sitemap lists /repair”

Repeat MN SRC A03 / MN HTTP A03 · “HTTP/1.1 301 Moved Permanently; Location: /lamp-repair”

- P1 status · **Verified**. Before “404”. Approved “301”. Observed “301”.
- P1 redirects · **Verified**. Before “\(absent\)”. Approved “https://maplenook.example/lamp-repair”. Observed “https://maplenook.example/lamp-repair”.
- P2 in\_sitemap · **Verified**. Before “yes”. Approved “no”. Observed “no”.

### https://maplenook.example/privacy

The privacy notice remains under the owner’s separate content control.

Baseline MN SRC B04 / MN HTTP B04 · “&lt;title&gt;Privacy notice&lt;/title&gt; &lt;h1&gt;Privacy notice&lt;/h1&gt;”

Repeat MN SRC A04 / MN HTTP A04 · “&lt;title&gt;Privacy notice&lt;/title&gt; &lt;h1&gt;Privacy notice&lt;/h1&gt;”

No approved field edits for this route.

## Mobile lab observation

- https://maplenook.example/ · Comparison unavailable. Matching mobile method and three runs in both captures are required.
- https://maplenook.example/lamp-repair · Median LCP 3210 ms → 2010 ms (-1200 ms). Refs MN Lab B02 / MN Lab A02 · Method Mobile cold Chrome 131 Lighthouse 12 MN1.

The medians summarize three lab runs per point under the named method. Field performance and visitor experiences require separate measurement.

## Search Console observation

Indexed in the supplied population: 1/2 → 2/2 (+1 URL). Dates 2026-12-16T03:00:00Z / 2026-12-17T03:00:00Z · Refs MN Search B / MN Search A · Property https://maplenook.example/ · Definition Owner checked URL Inspection indexed status. Population https://maplenook.example/, https://maplenook.example/lamp-repair.

Index counts describe the named property, URLs and dates. This evidence cannot establish search placement or attribute changes in traffic, enquiries or search outcomes to the release.

## Handback

Keep this report with the approved packet and restore point. Use the two evidence references on each route to reproduce the retest. Work marked open stays with the release operator. Recheck the same priority URLs around 30 days after release and use the same mobile method and Search Console population before comparing again.
