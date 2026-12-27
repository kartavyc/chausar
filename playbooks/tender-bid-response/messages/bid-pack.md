---
id: bid-pack
title: The pack for a bid, with its covering letter
channel: email
audience: client
purpose: The covering letter for one bid pack. It lists every checked document and the price sheet, says what was not checked, and says that the client signs and uploads it. It cannot be prepared before every document and the price sheet are checked.
subject: "Your bid pack is ready: {{ fields.label }}"
approval: always
variables: [fields, params, client, docs, price]
---
Hello {{ client.fields.contact_name? }},

The pack for {{ fields.label }} is ready. The bid closes on {{ date(fields.deadline) }}.

What is in the pack, every document checked against that day, against the name on your papers and against the portal's file limit:
{{#each docs}}- {{ item.fields.label }}, issued to {{ item.fields.holder_name }}{{#if item.fields.expires_on}}, valid until {{ date(item.fields.expires_on) }}{{/if}}, file {{ item.fields.file_ref }}
{{/each}}
The price sheet adds up to {{ money(price.fields.stated_total) }}. That is the total you chose; we added up your lines and did not set any price.

{{#if fields.gaps}}In the checklist we named these gaps, and nothing in the pack above closes a gap that no document answers. Whether it is enough is for the buyer to say:
{{ fields.gaps }}

{{/if}}What we did not check and cannot: whether the buyer will find you eligible, whether the bid is accepted or won, and anything in a document beyond its name, its dates, its type and its size. The earnest money, if the bid asks for it, is for you to arrange.

You sign and upload the pack yourself, with your own digital signature certificate and portal login. We do not hold either and we have not uploaded anything. When you have uploaded it, please send us the portal's acknowledgement so we can note it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
