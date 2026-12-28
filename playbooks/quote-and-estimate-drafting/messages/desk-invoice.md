---
id: desk-invoice
title: Note to the shop accounts contact
channel: letter
audience: client
purpose: Accompany the desk invoice after the owner issues it.
subject: "Estimating desk invoice for {{ fields.shop_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.owner_contact }},

The issued invoice covers the estimating pilot you accepted under {{ fields.pilot_acceptance }}. Its line item, issue date, due date and tax treatment relate to the desk fee. Your quotes to buyers stay in their own records.

If any charge differs from the agreed scope in {{ fields.pilot_scope }}, reply with the invoice number and the item you want us to check.

{{ params.desk_name }}
