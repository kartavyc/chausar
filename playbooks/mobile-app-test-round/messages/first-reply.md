---
id: first-reply
title: One reply to a release QA inquiry
channel: email
audience: prospect
purpose: Acknowledge a requested private conversation about a named release.
subject: "Functional QA for {{ fields.app_label }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.via == 'introduction'}}Your agency passed on your permission to discuss functional QA for {{ fields.app_label }}.{{else}}Thank you for asking about a functional test round for {{ fields.app_label }}.{{/if}}

Which release is next, and which journey would you most want checked before it goes out? We can agree which builds and devices to cover, then deliver a private report with observed outcomes and coverage gaps.

Please keep install invites and access details in your private channel. A build number and a short description of the journey are enough for this reply.

Regards,
{{ params.desk_name }}

Reply stop if you would prefer no further email.
