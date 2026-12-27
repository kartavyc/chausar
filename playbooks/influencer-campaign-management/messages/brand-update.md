---
id: brand-update
title: "Weekly update to the brand"
channel: email
audience: client
purpose: "One page a week while the campaign runs: each post and where it is, live links, and the figures in so far with their source and date. Covers what was recorded since the last update. No contact details and no fees."
subject: "Campaign update: {{ fields.name }}, to {{ date(today) }}"
approval: always
variables: [fields, params, brand, posts, results, today]
---
Hello {{ brand.contact_name? }},

This is the update for {{ fields.name }} to {{ date(today) }}.

{{#each posts}}- {{ item.fields.label }}: {{#if item.state == 'planned'}}terms not yet agreed{{/if}}{{#if item.state == 'confirmed'}}waiting for the creator's draft{{/if}}{{#if item.state == 'draft_in'}}draft received, being checked here{{/if}}{{#if item.state == 'in_review'}}draft with you for review{{/if}}{{#if item.state == 'changes'}}your changes are with the creator{{/if}}{{#if item.state == 'round_limit'}}waiting for a decision on more rounds of changes{{/if}}{{#if item.state == 'approved'}}approved, waiting for the creator to post{{/if}}{{#if item.state == 'posted'}}live, not yet checked by a person here{{/if}}{{#if item.state == 'fix_label'}}live, the ad label is being added{{/if}}{{#if item.state == 'verified'}}live and checked, figures being collected{{/if}}{{#if item.state == 'measured'}}live and checked, both sets of figures in{{/if}}{{#if item.state == 'missing'}}taken down after it went live{{/if}}{{#if item.state == 'missed'}}never posted{{/if}}{{#if item.state == 'cancelled'}}stopped{{/if}}.{{#if item.fields.post_url}} Live at {{ item.fields.post_url }}.{{/if}}{{#if item.state == 'in_review'}} Waiting for your answer on the draft.{{/if}}{{#if item.state == 'round_limit'}} Waiting for you to choose, as more rounds were asked for than agreed.{{/if}}{{#if item.state == 'missing'}} The post was found taken down; we are talking to the creator.{{/if}}{{#if item.state == 'fix_label'}} Went live without the ad label; the creator has been asked to add it.{{/if}}
{{/each}}
Figures so far are only the ones a creator or you sent us, and each is shown with where it came from and the date. We have not estimated any.

{{#each results}}- {{ item.fields.name }}: {{ number(item.fields.views)? }} views, {{ number(item.fields.likes)? }} likes, {{ number(item.fields.comments)? }} comments, {{ number(item.fields.link_clicks)? }} link clicks. Source: {{#if item.fields.source == 'creator_screenshot'}}the creator's own screenshot{{/if}}{{#if item.fields.source == 'creator_export'}}the creator's own export{{/if}}{{#if item.fields.source == 'brand_report'}}your own report{{/if}}{{#if item.fields.source == 'public_page'}}the creator's public page, looked at by a person{{/if}}, as of {{ date(item.fields.as_of) }}.
{{/each}}
Regards,
{{ params.owner_name }}
{{ params.business_name }}
