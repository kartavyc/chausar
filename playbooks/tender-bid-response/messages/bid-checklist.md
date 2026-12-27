---
id: bid-checklist
title: What the bid asks for and what is missing
channel: email
audience: client
purpose: The reading of one bid, sent to the client once it is opened and the owner has said go. It lists the bid's closing day, the documents it asks for and each gap, so the client knows what to send.
subject: "Your bid {{ fields.label }}: what it asks for"
approval: always
variables: [fields, params, client, docs]
---
Hello {{ client.fields.contact_name? }},

We have read the bid {{ fields.label }}. It closes on {{ date(fields.deadline) }} and must stay valid for {{ fields.validity_days? }} days after that.

What the bid asks for:
{{#if docs}}{{#each docs}}- {{ item.fields.label }}
{{/each}}{{else}}- Nothing has been listed yet.
{{/if}}
{{#if fields.gaps}}Gaps we found, which are our reading of the text and which you should check against the bid document yourself:
{{ fields.gaps }}
{{else}}We found no gap between the bid's text and what you told us you hold. That is our reading of the text, not the buyer's decision on your eligibility.
{{/if}}
Please send each document as a PDF no larger than {{ params.max_file_kb }} kilobytes, and tell us the name it is issued to and the day it expires. We check the name against your registration papers and the expiry against the day the bid closes and stays valid.

You sign and upload the pack yourself with your own certificate and login. Please do not send either to us.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
