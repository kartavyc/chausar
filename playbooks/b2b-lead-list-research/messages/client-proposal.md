---
id: client-proposal
title: "Proposal to a client"
channel: email
audience: prospect
purpose: "What the desk would do for a business that described the list it wants, what each side must do, what stays out and what it costs, at the owner's prices."
subject: "How we would build your list"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.sells? }}. Here is how we would build the list.

1. We write a brief with you: who the list is for as industry, size, region and roles, which companies to leave out and how many rows. You approve it before anything is searched.
2. We read public pages that allow reading: companies' own websites, public member lists and public registers. Each row records the page it was found on, the date, and the date we looked at that site's rules for readers.
3. A row holds one company and the one contact point it publishes. A named person's business address is listed only with the reason it is listed. A guessed address is labelled as a guess and is delivered only when a verifier's report says it is valid. A company that fits and publishes nothing is listed as having no published contact point.
4. We never collect personal mailbox addresses, numbers from bought or leaked databases, health, financial or children's data, or anything from a social network or behind a login.
5. A person at our desk looks at up to {{ params.sample_size }} of the rows, oldest first, before you get the list. You are not sent a sample. You get the list as a spreadsheet, with a letter that names every company in it, the companies with no published contact point and the ones we left out and why.
6. If a row bounces or names the wrong person, tell us the address and we replace it, taking up to {{ params.replace_days }} days from your report. If anybody asks to be left alone, tell us; they go on a suppression list that every later list is checked against.

What we need from you: who the list is for and the companies to leave out, such as your best customers, which we ask for in our first questions after you say yes, and how every message you send says how to opt out and carries your business address. You send; we do not write to anybody on the list, and you answer for what you send, including what the telecom rules require before a call.

Price

{{ money(params.setup_fee) }} to set up the list, plus {{ money(params.price_per_row) }} for each row that is delivered and stays on the list. A row that bounces and is not replaced is not charged.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to both.{{/if}} We cannot tell you how many people will reply.

If you would like to go ahead, reply and say so. If you would rather not hear from me again, reply stop and I will not write again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
