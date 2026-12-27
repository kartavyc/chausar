---
id: creator-terms
title: "Written terms for a creator to agree to"
channel: email
audience: prospect
purpose: "The exact terms for one creator and one campaign: posts and dates, fee and how it is paid, usage rights, exclusivity, the ad label, what the brand sees. These words, and no others, are what the creator agrees to; the stored copy is what was sent."
subject: "Terms for {{ campaign.name }}, version {{ fields.terms_version }}"
approval: always
variables: [fields, params, campaign, creator, deliverables]
---
Hello {{ creator.name? }},

Thank you for saying yes. These are the terms, exactly as they will be kept on record. Please read them all.

Campaign: {{ campaign.name }}, for {{ campaign.brand_name }}, promoting {{ campaign.product }}.

Posts you will make:
{{#each deliverables}}- {{ item.fields.label }}: a {{ item.fields.format }}, draft to us by {{ date(item.fields.draft_due_on) }}, live on {{ date(item.fields.due_on) }}.
{{/each}}
Fee: {{ money(fields.fee) }} for all of these posts. {{ money(fields.advance_amount) }} is paid before your first post goes live, and {{ money(fields.balance_amount) }} is paid {{ params.balance_days }} days after your last post has been checked live. We pay you; the brand does not. You send your payment details in a reply to this thread; we do not copy them into the campaign records.

Ad label: every post must carry {{ campaign.disclosure_label }} clearly in the post itself, not only in your profile. We check your draft for it, and we check the live post.

Changes: the brand may ask for up to {{ campaign.rounds_included }} rounds of changes on each draft. A further round is your choice.

Usage rights: {{#if fields.usage == 'organic_only'}}the posts stay on your own account; the brand has no right to use them elsewhere.{{/if}}{{#if fields.usage == 'brand_repost'}}the brand may repost them on its own pages, with your handle shown.{{/if}}{{#if fields.usage == 'paid_ads'}}the brand may run them as paid advertisements for {{ fields.usage_days }} days from the day each goes live, with your handle shown.{{/if}}

Exclusivity: {{#if fields.exclusivity_days > 0}}for {{ fields.exclusivity_days }} days from your last post you will not promote a competing brand in {{ fields.exclusive_category }}.{{else}}none.{{/if}}

What the brand sees: {{#if fields.brand_sees == 'posts_only'}}your handle, your drafts and your live links.{{/if}}{{#if fields.brand_sees == 'posts_and_results'}}your handle, drafts, live links and the figures you send, with where each came from. It does not see your fee.{{/if}}{{#if fields.brand_sees == 'posts_results_and_fee'}}your handle, drafts, live links, the figures you send, and your fee.{{/if}} It does not see your contact details. Your terms are kept apart from everyone else's, and nothing in this message is shared with anyone.

If a post is not made, is taken down, or goes live without the ad label and the label is not added {{ days(params.label_fix_days) }} after we ask, we hold the balance and talk to you before anything else is decided.

To agree, reply "I agree" and keep these words in your reply. If you want anything changed, tell us what, and we will send a new version; nothing applies until you have agreed to the words as sent and a person here has recorded it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
