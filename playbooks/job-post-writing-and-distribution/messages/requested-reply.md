---
id: requested-reply
title: Reply to an employer who requested help
channel: email
audience: prospect
purpose: Confirm the employer's requested introduction and ask which funded role needs an ad.
subject: Your job ad enquiry
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

You asked to hear from us through {{ fields.introduction_source }} about hiring at {{ fields.employer_name }}. Which paid role are you hiring for, and who on your team should approve the wording and review the applications?

We can help turn the confirmed duties, work hours and pay into an ad, then keep a record of the listings your team checks and closes. Please leave applicant details and account credentials out of your reply.

{{ params.desk_name }}

If your plans have changed or you'd rather hear no more, reply stop.
