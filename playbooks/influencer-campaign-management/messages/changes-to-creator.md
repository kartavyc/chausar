---
id: changes-to-creator
title: "The brand's changes, passed on"
channel: email
audience: prospect
purpose: "Passes on exactly what the brand asked to change in a draft, with which round it is. Names the brand's words only; nothing about the brand's budget or any other creator."
subject: "Changes to your draft for {{ fields.label }}"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

{{ campaign.brand_name }} has looked at your draft for {{ fields.label }} and asked for these changes, in its own words:

{{ fields.change_notes }}

This is round {{ fields.rounds_used }} of the {{ campaign.rounds_included }} agreed. {{#if fields.rounds_used > campaign.rounds_included}}It is more than was agreed, so it is your choice whether to make it. Tell us if you would rather not.{{/if}}

When the new draft is ready, reply to this thread with the caption and a link, as before.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
