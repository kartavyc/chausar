---
id: verified-handoff
title: Verified website repair handoff
channel: document
audience: client
purpose: Reconcile the exact approved changes to independent after evidence and label the measured outcomes.
subject: "Website repair handoff for {{ fields.label }}"
approval: always
variables: [fields, result]
---
# Website repair handoff

{{ result.scope }}

Release recorded at {{ result.released_at }} UTC under {{ result.release_ref }}. Baseline captured at {{ result.baseline_at }} UTC. Repeat captured at {{ result.repeat_at }} UTC. Crawl method {{ result.method }}. Robots evidence {{ result.robots }}. Sitemap evidence {{ result.sitemap }}.

Coverage: {{ result.url_count }} routes retested. {{ result.verified }} of {{ result.planned }} approved field edits verified, {{ result.open }} open.

## Exact page evidence and outcomes

{{ result.pages }}

## Mobile lab observation

{{ result.lab }}

The medians summarize three lab runs per point under the named method. Field performance and visitor experiences require separate measurement.

## Search Console observation

{{ result.search }}

Index counts describe the named property, URLs and dates. This evidence cannot establish search placement or attribute changes in traffic, enquiries or search outcomes to the release.

## Handback

Keep this report with the approved packet and restore point. Use the two evidence references on each route to reproduce the retest. Work marked open stays with the release operator. Recheck the same priority URLs around 30 days after release and use the same mobile method and Search Console population before comparing again.
