---
id: campaign-report
title: "Final report to the brand"
channel: email
audience: client
purpose: "What the campaign delivered, post by post, with each figure's source and date, how many posts were on time and carried the label first time, and what could not be checked. Worked out in code from the records; no model estimated anything in it."
subject: "Final report: {{ fields.name }}"
approval: always
variables: [fields, params, metrics, posts, results, fee_rows, brand, today]
---
Hello {{ brand.contact_name? }},

This is the final report for {{ fields.name }}, to {{ date(today) }}.

What was delivered: {{ coalesce(metrics.posts_live, 0) }} posts checked live by a person, of which {{ coalesce(metrics.posts_on_time, 0) }} went live on or before their date and {{ coalesce(metrics.label_right_first_time, 0) }} carried the ad label when first checked. {{ coalesce(metrics.creators_completed, 0) }} of {{ coalesce(metrics.creators_in_campaign, 0) }} creators completed every post in their agreement. Creator fees agreed in total: {{ money(coalesce(metrics.fees_committed, 0)) }}.{{#if len(fee_rows) > 0}} Creators who agreed that you may see their fee:{{#each fee_rows}} {{ item.fields.name }}, {{ money(item.fields.fee) }};{{/each}}{{/if}}

The posts:
{{#each posts}}- {{ item.fields.label }}: {{#if item.state == 'planned'}}terms not yet agreed{{/if}}{{#if item.state == 'confirmed'}}waiting for the creator's draft{{/if}}{{#if item.state == 'draft_in'}}draft received, being checked here{{/if}}{{#if item.state == 'in_review'}}draft with you for review{{/if}}{{#if item.state == 'changes'}}your changes are with the creator{{/if}}{{#if item.state == 'round_limit'}}waiting for a decision on more rounds of changes{{/if}}{{#if item.state == 'approved'}}approved, waiting for the creator to post{{/if}}{{#if item.state == 'posted'}}live, not yet checked by a person here{{/if}}{{#if item.state == 'fix_label'}}live, the ad label is being added{{/if}}{{#if item.state == 'verified'}}live and checked, figures being collected{{/if}}{{#if item.state == 'measured'}}live and checked, both sets of figures in{{/if}}{{#if item.state == 'missing'}}taken down after it went live{{/if}}{{#if item.state == 'missed'}}never posted{{/if}}{{#if item.state == 'cancelled'}}stopped{{/if}}{{#if item.fields.post_url}}, {{ item.fields.post_url }}{{/if}}{{#if item.fields.posted_on}}, posted {{ date(item.fields.posted_on) }}{{#if item.fields.posted_on_time}}, on its date or before{{else}}, after its date{{/if}}{{/if}}{{#if item.fields.verified_on}}{{#if item.fields.label_right_first_time}}, ad label right when first checked{{else}}, ad label was not there when first checked and was added after we asked{{/if}}{{/if}}.
{{/each}}
The figures:
{{#each results}}- {{ item.fields.name }}: {{ number(item.fields.views)? }} views, {{ number(item.fields.likes)? }} likes, {{ number(item.fields.comments)? }} comments, {{ number(item.fields.saves)? }} saves, {{ number(item.fields.shares)? }} shares, {{ number(item.fields.link_clicks)? }} link clicks. Source: {{#if item.fields.source == 'creator_screenshot'}}the creator's own screenshot{{/if}}{{#if item.fields.source == 'creator_export'}}the creator's own export{{/if}}{{#if item.fields.source == 'brand_report'}}your own report{{/if}}{{#if item.fields.source == 'public_page'}}the creator's public page, looked at by a person{{/if}}, true on {{ date(item.fields.as_of) }}.
{{/each}}
How to read them: each figure is what the creator's screenshot or export, or your own report, showed on the date given. We checked it against that screenshot or export, and we did not measure or estimate any of it. A post with no figures here means none were sent. We cannot tell you how many sales came from a post unless you send the promo code or link results, and we have not guessed.

What we could not check: reach that creators did not send, anything after the dates above, and whether any post was taken down after we last looked.

Thank you for working with us.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
