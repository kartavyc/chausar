---
id: client-intro
title: First note to a business an accountant introduced
channel: email
audience: prospect
purpose: The first note to a business after their accountant introduced them. Ask the owner before sending.
subject: "{{ referred_by.firm }} suggested we write about your supplier invoices"
approval: always
variables: [fields, params, referred_by]
---
Hello {{ fields.contact_name? }},

{{ referred_by.name? }} at {{ referred_by.firm }} suggested I write to you. I run {{ params.business_name }} in {{ params.city }}, and we check the supplier invoices of businesses like {{ fields.business_name }} each month.

You send us your purchase register as your software exports it and the GSTR-2B for the month, and we compare them invoice by invoice. You get one report: invoices your suppliers have not filed, invoices in the GSTR-2B you have not booked, lines keyed twice or with a wrong GSTIN, and bills unpaid for a long time. Each item names the row of your file it comes from.

If that would help, reply with roughly how many supplier invoices you book in a month, which software you keep your books in, and whether you or your CA can download the GSTR-2B each month. If your bills are mostly on paper and never keyed in, or you are looking for someone to file your returns, we are not the right desk.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop" and we will not write again.
