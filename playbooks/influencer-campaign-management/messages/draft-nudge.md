---
id: draft-nudge
title: "A draft is due"
channel: email
audience: prospect
purpose: "The request for a draft a few days before it is due, and the reminder if it is late. Polite and factual, with nothing sharper; the owner is told separately when a creator goes quiet."
subject: "Your draft for {{ fields.label }}"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

{{#if coalesce(fields.nudges, 0) == 0}}This is {{ params.business_name }} about {{ fields.label }} for {{ campaign.name }}. Its draft is due on {{ date(fields.draft_due_on) }}.{{else}}A reminder from {{ params.business_name }} about {{ fields.label }} for {{ campaign.name }}. The draft was due on {{ date(fields.draft_due_on) }}{{#if days_since(fields.draft_due_on) > 0}}, so it is a few days late{{/if}}.{{/if}}

When it is ready, reply to this thread with the caption in the email and a link to the video or image. Remember the ad label, {{ campaign.disclosure_label }}, in the caption. If something has got in the way, tell us and we will see what can move.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
