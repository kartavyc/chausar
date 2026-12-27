---
id: order-brief
title: "The brief, for the client's approval"
channel: email
audience: client
purpose: "The brief exactly as the list will be built from it, sent to the client to approve before anything is searched."
subject: "Your brief for approval: {{ fields.name }}"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

Here is the brief for {{ fields.name }}. Please read each line, and reply "approved" or tell us what to change.

Rows agreed: {{ fields.target_rows }} companies
Industry: {{ fields.industry? }}
Company size: {{ fields.size_band? }}
Region: {{ fields.region? }}
Roles wanted: {{ fields.roles? }}
Companies and kinds to leave out: {{ fields.exclusions? }}

{{ fields.brief? }}

What each row holds: the company, its website and city, the contact point it publishes and what kind it is, the page it was found on, the date, why it fits, and what a verifier says about the address if one was run.

We never collect personal mailbox addresses, numbers from bought or leaked databases, health, financial or children's data, or anything from a social network, a site that forbids reading, or behind a login. If a person asks to be left alone, we keep them on a suppression list and never list them again.

You send to the list yourself, and you answer for what you send. Every message must say how a person can ask not to hear from you again, and carry your business address.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
