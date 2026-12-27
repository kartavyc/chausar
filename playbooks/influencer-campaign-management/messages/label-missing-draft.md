---
id: label-missing-draft
title: "A draft has no ad label"
channel: email
audience: prospect
purpose: "Sent to the creator when a draft arrives without the exact ad label or with words the brief does not allow. The draft does not go to the brand and no round of changes is used."
subject: "{{ fields.label }}: one thing to change before the brand sees it"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

Thank you for the draft of {{ fields.label }}. Before we send it to {{ campaign.brand_name }} it needs a change first. Please check that the caption carries the ad label {{ campaign.disclosure_label }} in the caption itself and makes no claim the brief rules out.

Please reply to this thread with the corrected caption and the link to the draft. This does not count as one of the brand's rounds of changes.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
