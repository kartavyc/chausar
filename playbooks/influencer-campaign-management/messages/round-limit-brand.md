---
id: round-limit-brand
title: "More rounds of changes than agreed"
channel: email
audience: client
purpose: "Told to the brand when it asks for more rounds of changes than were agreed. Says what is possible, without a price, and asks which it prefers."
subject: "More changes than the agreed rounds: {{ fields.label }}"
approval: always
variables: [fields, params, campaign, round]
---
Hello {{ campaign.brand_name }} team,

You asked for another round of changes on {{ fields.label }}. Your agreement includes {{ campaign.rounds_included }} rounds and this would be round {{ round }}.

A further round needs the creator's yes, because it is outside what they agreed to, and it may cost more. We will tell you what, if anything, before it goes ahead. You can also approve the last draft as it is.

Please reply with "one more round" or "approve as it is".

Regards,
{{ params.owner_name }}
{{ params.business_name }}
