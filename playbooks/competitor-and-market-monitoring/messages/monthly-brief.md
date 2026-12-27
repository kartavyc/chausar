---
id: monthly-brief
title: The monthly brief to a client
channel: email
audience: client
purpose: What changed on the rivals' public pages since last month, what was looked at and found unchanged, what could not be used and why, and up to three things to consider that say they are our reading. Every line counted from the records, with its page address, day and saved copy.
subject: "{{ month(period) }}: what your rivals changed, for {{ fields.business_name }}"
approval: always
variables: [fields, params, metrics, period, listed, rivals]
---
Hello {{ fields.contact_name? }},

Here is the brief for {{ month(period) }} on the rivals you asked us to watch:
{{#each rivals}}- {{ item.fields.name }}, {{ item.fields.website? }}{{#if item.fields.listed_company}} (a company whose shares are traded; nothing here is advice on its shares){{/if}}
{{/each}}
Every line below comes from a page that anybody can open, and has the address of the page, the day we read it and where our saved copy is. A page that needed a login is not used; it is listed under what could not be used.

Pages and items we looked at, counted from our records: {{ coalesce(metrics.captures_all, 0) }}
- Showed something to report, a change since last month or a page seen for the first time: {{ coalesce(metrics.changes_found, 0) }}
- Looked at and found unchanged: {{ coalesce(metrics.pages_unchanged, 0) }}
- Could not be used, with the reason below: {{ coalesce(metrics.left_out, 0) }}
- Not explained by any of these: {{ coalesce(metrics.captures_all, 0) - coalesce(metrics.changes_found, 0) - coalesce(metrics.pages_unchanged, 0) - coalesce(metrics.left_out, 0) }}

What we found, by kind

Prices: {{ coalesce(metrics.price_changes, 0) }}
{{#if listed.price_changes}}{{#each listed.price_changes}}- {{ item.competitor.name }}: {{ item.fields.what }} Price as published: {{ item.fields.price_number }} {{ item.fields.price_currency }}. {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Products and offers: {{ coalesce(metrics.product_changes, 0) }}
{{#if listed.product_changes}}{{#each listed.product_changes}}- {{ item.competitor.name }}: {{ item.fields.what }} {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Hiring: {{ coalesce(metrics.hiring_changes, 0) }}
{{#if listed.hiring_changes}}{{#each listed.hiring_changes}}- {{ item.competitor.name }}: {{ item.fields.what }} {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Advertising: {{ coalesce(metrics.ads_seen, 0) }}
{{#if listed.ads_seen}}{{#each listed.ads_seen}}- {{ item.competitor.name }}: {{ item.fields.what }} {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Reviews, as published: {{ coalesce(metrics.reviews_seen, 0) }}
{{#if listed.reviews_seen}}{{#each listed.reviews_seen}}- {{ item.competitor.name }}: {{ item.fields.what }} {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
News and notices: {{ coalesce(metrics.market_news, 0) }}
{{#if listed.market_news}}{{#each listed.market_news}}- {{ item.competitor.name }}: {{ item.fields.what }} {{#if item.fields.first_look}}This is the first time we looked at this page, so there is nothing to compare it with.{{else}}Last month the same page showed: {{ item.fields.before }}{{/if}} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Looked at and found unchanged: {{ coalesce(metrics.pages_unchanged, 0) }}
{{#if listed.pages_unchanged}}{{#each listed.pages_unchanged}}- {{ item.competitor.name }}: {{ item.fields.what }} Page: {{ item.fields.source_url }}, read on {{ date(item.fields.captured_on) }}. Saved copy: {{ item.fields.snapshot_ref }}.
{{/each}}{{else}}- None.
{{/if}}
Could not be used: {{ coalesce(metrics.left_out, 0) }}
{{#if listed.left_out}}{{#each listed.left_out}}- {{ item.competitor.name }}, {{ item.fields.label }}{{#if item.fields.source_url}} ({{ item.fields.source_url }}){{/if}}: {{ item.fields.reject_reason }}
{{/each}}{{else}}- None.
{{/if}}
Things you could consider. These are our reading of the lines above. They were not seen on any page, and nobody at a rival said them.
{{#if listed.suggestions}}{{#each listed.suggestions}}- {{ item.fields.text }} How sure we are: {{ item.fields.confidence }}. It rests on the line: {{ item.evidence.label }}.
{{/each}}{{else}}- None this month; no line gave us enough to suggest anything.
{{/if}}
This is a monthly read of public pages, not an alert, and it does not say that nothing else changed. If a line looks wrong to you, write back and say which one. If it is wrong we take it back and write to you with the correction.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
