---
id: proposal
title: Proposal to a business
channel: email
audience: client
purpose: What the monthly brief is and is not, what we need from the business, and what it costs.
subject: "What a monthly brief on your rivals looks like for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us what {{ fields.business_name }} needs. Here is what we would do each month.

1. You name the rivals you want watched, up to {{ params.max_competitors }}, with their websites, and tell us which decisions the brief should help with. We agree the public pages to look at for each rival with you.
2. Near the end of each month we read those pages. We keep a copy of what we read, with the page address and the day.
3. A day or so later you get one brief. It lists what changed since last month, grouped by kind: prices, products and offers, hiring, advertising, reviews, and news or notices. It lists the pages we looked at and found unchanged, and the pages we could not use and why. It ends with at most three things you could consider. Each says it is our reading, not something seen on a page, and which line it rests on.

We read only pages that anybody can open, and only where the site's own rules allow it. We do not sign in, join private groups, use made-up names or ask a rival's staff anything. We do not change, buy or remove reviews, and we do not write briefs that guide buying or selling shares.

This is a monthly read, not an alert the day a page changes, and we cannot say that we saw every change a rival made. What we looked at is written in each brief.

Price

{{ money(params.monthly_fee) }} a month for up to {{ params.max_competitors }} rivals.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} If you name more, we will agree another price before we start.

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

If you would like to go ahead, reply and say so, and we will send the questions we need answered.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
