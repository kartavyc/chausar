---
id: post-approved
title: "The draft is approved"
channel: email
audience: prospect
purpose: "Tells the creator the brand approved the draft, with the approved caption and the date to post."
subject: "{{ fields.label }}: approved"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

{{ campaign.brand_name }} approved your draft for {{ fields.label }}. Please post it on {{ date(fields.due_on) }} with the caption below, including the ad label {{ campaign.disclosure_label }}, and reply to this thread with the link once it is live.

{{ fields.caption }}

Thank you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
