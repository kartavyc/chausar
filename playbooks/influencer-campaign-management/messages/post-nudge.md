---
id: post-nudge
title: "A post is due to go live"
channel: email
audience: prospect
purpose: "A short reminder, sent on the day an approved post is due and after, with the approved caption and the label. Factual and kind."
subject: "{{ fields.label }}: ready to go live"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

{{ fields.label }} for {{ campaign.name }} is approved and was due to go live on {{ date(fields.due_on) }}.

Please post it with the approved caption, including the ad label {{ campaign.disclosure_label }}, then reply to this thread with the link to the live post. If the date does not work any more, say so and we will ask the brand.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
