---
id: label-fix
title: "The ad label is missing from a live post"
channel: email
audience: prospect
purpose: "Asks the creator to add the agreed ad label to a live post, kindly and plainly, with how long they have."
subject: "{{ fields.label }}: the ad label is missing"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

Thank you for posting {{ fields.label }}. When a person here looked at it, the ad label {{ campaign.disclosure_label }} was not visible in the post. Your agreement says every post carries it, and it protects you as well as the brand: both can receive a notice when a paid post does not say that it is paid.

Please add it to the caption of the live post and reply to this thread when you have. You have {{ days(params.label_fix_days) }} from this note. If it is not added then, we hold the balance as the terms say and talk to you first.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
