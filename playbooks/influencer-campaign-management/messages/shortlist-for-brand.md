---
id: shortlist-for-brand
title: "Shortlist of creators, for the brand's approval"
channel: email
audience: client
purpose: "The creators the desk would ask, each with reach and engagement shown with where the figure came from and when, for the brand to approve before anyone is written to. No contact details and no fees."
subject: "Creators we would ask for {{ fields.name }}"
approval: always
variables: [fields, params, brand, creators]
---
Hello {{ brand.contact_name? }},

These are the creators we would ask for {{ fields.name }}. A person at our desk looked at each one's public profile or was sent the figures by the creator. Each figure shows where it came from and the date it was true, and none of it is our estimate.

{{#each creators}}- {{ item.fields.handle }}, {{ item.fields.niche? }}, {{ item.fields.city? }}. {{ number(item.fields.followers) }} followers; average {{ number(item.fields.avg_likes) }} likes and {{ number(item.fields.avg_comments) }} comments on recent posts, which is {{ round(item.fields.engagement_pct, 1) }} percent of followers. Source: {{#if item.fields.figures_source == 'creator_screenshot'}}the creator's own screenshot{{/if}}{{#if item.fields.figures_source == 'creator_export'}}the creator's own export{{/if}}{{#if item.fields.figures_source == 'brand_report'}}your own report{{/if}}{{#if item.fields.figures_source == 'public_page'}}the creator's public page, looked at by a person{{/if}}, as of {{ date(item.fields.figures_as_of) }}.
{{/each}}
We have not asked any of them yet. Please reply with the handles you approve, and tell us if any should not be asked. We check followers and comments by eye; a creator with signs of bought followers is left off.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
