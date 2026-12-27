---
id: month-report
title: The month's report to a shop
channel: email
audience: client
purpose: How many posts were promised, how many went out and the reason for each that did not, every line counted from the records, and only the figures somebody gave us.
subject: "{{ month(period) }}: what went out for {{ fields.name }}"
approval: always
variables: [fields, params, metrics, period, listed]
---
Hello {{ fields.contact_name? }},

Here is {{ month(period) }} for {{ fields.name }}.

Posts in the plan: {{ params.posts_in_plan }}

Went out: {{ coalesce(metrics.posts_delivered, 0) }}
{{#each listed.posts_delivered}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
You asked us to drop: {{ coalesce(metrics.posts_withdrawn, 0) }}
{{#each listed.posts_withdrawn}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
Not posted, we had no usable picture of yours: {{ coalesce(metrics.missed_no_picture, 0) }}
{{#each listed.missed_no_picture}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
Not posted, written but without your yes by its day: {{ coalesce(metrics.missed_not_approved, 0) }}
{{#each listed.missed_not_approved}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
Not posted by us, though it was ours to do: {{ coalesce(metrics.missed_by_us, 0) }}
{{#each listed.missed_by_us}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
Never planned this month: {{ max(params.posts_in_plan - coalesce(metrics.posts_in_month, 0), 0) }}

Not explained by any of these: {{ params.posts_in_plan - coalesce(metrics.posts_delivered, 0) - coalesce(metrics.posts_withdrawn, 0) - coalesce(metrics.missed_no_picture, 0) - coalesce(metrics.missed_not_approved, 0) - coalesce(metrics.missed_by_us, 0) - max(params.posts_in_plan - coalesce(metrics.posts_in_month, 0), 0) }}

Extra posts you asked for that went out: {{ coalesce(metrics.extra_posts, 0) }}
{{#each listed.extra_posts}}  {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{#if empty(item.fields.text)}}{{ item.fields.topic }}{{else}}{{ first_words(item.fields.text, 6) }}{{/if}}
{{/each}}
{{#if coalesce(metrics.figures_given, 0) > 0}}Figures you or your page gave us this month, added up as they were given:
- People reached: {{ number(coalesce(metrics.reach_given, 0)) }}
- Profile visits: {{ number(coalesce(metrics.visits_given, 0)) }}
- Enquiries you logged: {{ number(coalesce(metrics.enquiries_given, 0)) }}

These add up the figures of separate stretches of the month. One person who saw the page in two of them is counted in both, so "people reached" is not the number of different people.
{{else}}Nobody gave us figures for reach, profile visits or enquiries this month, so we show none. If you send them, they appear here as you gave them.{{/if}}

If a line looks wrong against your own page, tell us and we will correct it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
