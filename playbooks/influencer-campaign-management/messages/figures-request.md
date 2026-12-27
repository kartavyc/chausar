---
id: figures-request
title: "Figures for a post"
channel: email
audience: prospect
purpose: "Asks the creator for a post's figures at a set point after it went live, from the platform's own insights, as a screenshot or an export, with the date. Asked twice, for the two sets."
subject: "Figures for {{ fields.label }}"
approval: always
variables: [fields, params, campaign, creator, which]
---
Hello {{ creator.name? }},

{{ fields.label }} went live on {{ date(fields.posted_on) }}. This is the {{ which }} set of figures we need for the brand's report.

Please open the post's insights in the app and reply to this thread with a screenshot or an export that shows views, likes, comments, saves, shares and, if you used the link, clicks, with the date you took it. You can also type the numbers in the email next to the screenshot. We keep each number with its source and the date, and we do not estimate any of them.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
