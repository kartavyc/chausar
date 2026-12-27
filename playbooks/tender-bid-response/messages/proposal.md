---
id: proposal
title: Proposal to a firm
channel: email
audience: client
purpose: What the bid pack is and is not, what we need from the firm, and what it costs.
subject: "How we would prepare your bid, for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.business_name }}. Here is how we would prepare one bid.

1. You send us the bid's number, the day it closes and its text. If fewer than {{ params.min_days_left }} days are left, we will say so and not take it on, so you are not rushed into a mistake.
2. We read the bid and write you a checklist: the documents it asks for, any clause that looks like one you may not meet, and how long it stays valid. You decide whether to go on.
3. You send the documents. We check each for its file type and size, the day it expires against the day the bid closes and stays valid, and the name on it against the name on your registration. A document that fails goes back to you with the reason.
4. You give us your prices and the total you will quote. We add up the lines and check the total. The price is yours; we never suggest one.
5. We hand you one pack with a letter that lists everything in it. You sign and upload it yourself with your own certificate and login. We never hold either.

What we do not do: sign or upload for you, pay earnest money, tell you what to charge, learn what others will charge, or promise that a bid is accepted. The buyer reads the bid document and decides.

Price

{{ money(params.fee_per_bid) }} for each bid pack, charged once when the pack is handed over.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

If you would like to go ahead, reply and say so, and we will send the questions we need answered.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
