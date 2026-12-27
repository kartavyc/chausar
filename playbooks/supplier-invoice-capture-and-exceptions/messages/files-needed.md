---
id: files-needed
title: Files still needed for a month
channel: email
audience: client
purpose: Asked once a week for a month whose files have not all arrived, naming exactly which ones are missing, so a month is never reported when a file is not in.
subject: "{{ month(fields.month) }}: files still needed"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

To check your supplier invoices for {{ month(fields.month) }} we are still waiting for:

{{#if not fields.has_register}}- your purchase register for {{ month(fields.month) }}
{{/if}}{{#if not fields.has_2b}}- the GSTR-2B for {{ month(fields.month) }}, the Excel file from the GST portal
{{/if}}{{#if client.sends_payables and not fields.has_payables}}- your list of unpaid supplier bills
{{/if}}
They were due on {{ date(fields.due_on) }}. Please send each one as you download it. Until they are all here we do not report the month, because a report with a file missing would show invoices as missing that are not.

If you cannot get one of them, tell me which and why, and I will decide with you whether to hold the month.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
