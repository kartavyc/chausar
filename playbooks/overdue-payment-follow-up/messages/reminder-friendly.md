---
id: reminder-friendly
title: Reminder 1, friendly
channel: email
audience: client_customer
purpose: A gentle first note a few days after an invoice falls due, from the client's mailbox.
subject: "Invoice {{ fields.number }} from {{ client.business_name }}"
approval: always
variables: [fields, client]
---
{{#if client.tone == 'formal'}}Dear{{else}}Hello{{/if}} {{ fields.debtor_contact? }},

A gentle note from {{ client.business_name }} that invoice {{ fields.number }}{{#if fields.issued_on}}, dated {{ fields.issued_on }},{{/if}} was due for payment on {{ fields.due_on }}. The amount still owed is {{ money(fields.outstanding) }}{{#if fields.outstanding < fields.amount}}, after the payments already received{{/if}}.

If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.

{{#if client.tone == 'warm'}}Warm regards{{else}}Regards{{/if}},
{{ client.sender_name }}
{{ client.business_name }}
