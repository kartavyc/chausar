---
id: files-needed
title: Files still needed for a month
channel: email
audience: client
purpose: Sent at most once a week for a month whose files are not all in, naming each one that is missing, so a month is never reported from part of the books.
subject: "{{ month(fields.month) }}: files still needed"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

To prepare your report for {{ month(fields.month) }} we are still waiting for:

{{#if not fields.has_tb}}- your trial balance for {{ month(fields.month) }}, with one row for each ledger and its group
{{/if}}{{#if client.sends_bank and not fields.has_bank}}- the balances on your bank statements on the last day of {{ month(fields.month) }}, one for each bank ledger
{{/if}}
They were due on {{ date(fields.due_on) }}. Please send each one as you export it. Until they are all here we do not report the month, because a report from part of your books would show figures that are not yours.

If one of them cannot be had, write back which and why, and we will agree together whether the month is held.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
