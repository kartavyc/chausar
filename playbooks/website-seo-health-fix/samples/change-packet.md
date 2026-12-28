# Website change packet

Approved origin https://maplenook.example · Operator Maple Nook site maintainer · Accepted quote MN Quote A · Restore point MN Restore A

Baseline 2026-12-16T03:00:00Z UTC. 4 scoped routes, 9 proposed field edits. Crawl method MN rendered production crawl v1. Robots evidence MN Robots B. Sitemap evidence MN Sitemap B.

## Review and release order

P1 covers response, redirects and crawl or index directives. P2 covers canonical and sitemap consistency. P3 covers approved metadata and headings. Treat related directives and route changes as one staging check. Review every affected value before releasing its group.

1. P1 https://maplenook.example/lamp-repair · meta\_noindex · “yes” → “no” · Clear the page-level indexing directive for this route. Evidence MN SRC B02 / MN HTTP B02.
2. P1 https://maplenook.example/repair · status · “404” → “301” · Use the approved permanent route mapping. Evidence MN SRC B03 / MN HTTP B03.
3. P1 https://maplenook.example/repair · redirects · “\(absent\)” → “https://maplenook.example/lamp-repair” · Reach the verified destination in one hop. Evidence MN SRC B03 / MN HTTP B03.
4. P2 https://maplenook.example/lamp-repair · canonical · “https://maplenook.example/” → “https://maplenook.example/lamp-repair” · Declare the exact agreed URL as its sole canonical. Evidence MN SRC B02 / MN HTTP B02.
5. P2 https://maplenook.example/lamp-repair · in\_sitemap · “no” → “yes” · List the intended canonical URL in the sitemap inventory. Evidence MN SRC B02 / MN HTTP B02.
6. P2 https://maplenook.example/repair · in\_sitemap · “yes” → “no” · Use the approved destination in the sitemap. Evidence MN SRC B03 / MN HTTP B03.
7. P3 https://maplenook.example/lamp-repair · title · “Maple Nook Workshop” → “Table lamp repairs in Pune \| Maple Nook” · Use the agreed factual search title for the page purpose. Evidence MN SRC B02 / MN HTTP B02 · Copy review MN Copy 02.
8. P3 https://maplenook.example/lamp-repair · description · “\(absent\)” → “Bring your table lamp for a wiring and switch assessment in Pune.” · Summarize the service in the approved wording. Evidence MN SRC B02 / MN HTTP B02 · Copy review MN Copy 02.
9. P3 https://maplenook.example/lamp-repair · h1 · “Services” → “Table lamp repairs” · Use the approved visible page heading. Evidence MN SRC B02 / MN HTTP B02 · Copy review MN Copy 02.

## Per-page baseline evidence

- https://maplenook.example/ · MN SRC B01 / MN HTTP B01 · HTTP 200 · Source excerpt: “&lt;title&gt;Maple Nook Workshop&lt;/title&gt; &lt;h1&gt;Maple Nook Workshop&lt;/h1&gt;”.
- https://maplenook.example/lamp-repair · MN SRC B02 / MN HTTP B02 · HTTP 200 · Source excerpt: “&lt;title&gt;Maple Nook Workshop&lt;/title&gt; &lt;meta name="robots" content="noindex"&gt; &lt;link rel="canonical" href="https://maplenook.example/"&gt; &lt;h1&gt;Services&lt;/h1&gt;”.
- https://maplenook.example/repair · MN SRC B03 / MN HTTP B03 · HTTP 404 · Source excerpt: “HTTP/1.1 404 Not Found; old sitemap lists /repair”.
- https://maplenook.example/privacy · MN SRC B04 / MN HTTP B04 · HTTP 200 · Source excerpt: “&lt;title&gt;Privacy notice&lt;/title&gt; &lt;h1&gt;Privacy notice&lt;/h1&gt;”.

The named operator should confirm the exact live or staged values against each baseline and confirm a restorable backup. If a protected route changes, a redirect loops, a key response fails, or a before value has drifted, pause the release and return a fresh capture to the owner. After deployment, record the date, operator, release receipt and smoke test. Keep the restore point available until the retest and handoff are accepted.
