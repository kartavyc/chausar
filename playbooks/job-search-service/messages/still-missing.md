---
id: still-missing
title: What is still missing
channel: email
audience: client
purpose: Sent when an answer to the first questions was missing or could not be used. Asks only for that.
subject: "Nearly there: what we still need from you"
approval: always
variables: [fields, params, missing]
---
Hello {{ fields.name }},

Thank you for your answers. We cannot go on without this:

{{#each missing}}- {{ item }}
{{/each}}
Please put it in a reply together with the answers you already gave, so that we have them in one place.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
