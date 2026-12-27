---
id: proposal
title: Proposal to a shop
channel: email
audience: client
purpose: What we would do for a shop that fits, and what it costs.
subject: "What a month of posts looks like for {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.name }}. Here is what we would do each month.

1. You send us your own pictures, and tell us which ones show people who agreed to be shown. We use nothing else, and never pictures from anywhere else. We need {{ params.min_pictures }} to begin with.
2. We add ourselves as a partner on your Facebook Page and Instagram account. Please never send us a password.
3. Before the month starts we plan {{ params.posts_in_plan }} posts, each with its day and its picture, and write every one from your own offer, quoted exactly as you give it.
4. You get one letter that shows every post in full. You say yes to the month, or tell us what to change. If you change your mind after saying yes, or your offer changes, the posts it touches come back to you and are not posted until you say yes to them again.
5. The posts go out on their days. After the month you get a report with how many were planned, how many went out and why each of the others did not, and any figures you or your page gave us.

This does not include reels or video, paid advertising, or answering your customers' comments and messages. We do not buy followers or likes and cannot promise sales.

Price

{{ money(params.monthly_fee) }} a month for the {{ params.posts_in_plan }} posts. Each extra post you ask for costs {{ money(params.extra_post_fee) }}, shown on its own line.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to both.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
