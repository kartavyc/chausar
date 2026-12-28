---
id: change-packet
title: Exact website change packet
channel: document
audience: client
purpose: Let the owner review exact per-page edits and their direct evidence before instructing a release operator.
subject: "Website change packet for {{ fields.label }}"
approval: always
variables: [fields, result]
---
# Website change packet

{{ result.scope }}

Baseline {{ result.baseline_at }} UTC. {{ result.url_count }} scoped routes, {{ result.planned }} proposed field edits. Crawl method {{ result.method }}. Robots evidence {{ result.robots }}. Sitemap evidence {{ result.sitemap }}.

## Review and release order

P1 covers response, redirects and crawl or index directives. P2 covers canonical and sitemap consistency. P3 covers approved metadata and headings. Treat related directives and route changes as one staging check. Review every affected value before releasing its group.

{{ result.changes }}

## Per-page baseline evidence

{{ result.evidence }}

The named operator should confirm the exact live or staged values against each baseline and confirm a restorable backup. If a protected route changes, a redirect loops, a key response fails, or a before value has drifted, pause the release and return a fresh capture to the owner. After deployment, record the date, operator, release receipt and smoke test. Keep the restore point available until the retest and handoff are accepted.
