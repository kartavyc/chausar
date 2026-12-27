---
id: files-needed
title: Files still needed for a month
channel: email
audience: client
purpose: Asked once a week for a month whose files have not all arrived, naming exactly which ones are missing, so a month is never reported as complete when it is not.
subject: "{{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}}, {{ month(fields.month) }}: files still needed"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

To reconcile {{ month(fields.month) }} on {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}} we are still waiting for:

{{#if not fields.has_settlement}}- the settlement report (the flat file, version 2)
{{/if}}{{#if not fields.has_orders}}- the orders report
{{/if}}{{#if not fields.has_bank}}- your bank statement, running to the tenth of the following month
{{/if}}
They were due on {{ date(fields.due_on) }}. Please download the reports from your seller account, and the statement from your bank, and reply with each as it is; we read the file you send, with a layout the owner confirms with you. Until all of them are here we will not report the month, because a report with a file missing would show payouts without orders or orders without payouts.

If you cannot get one of them, tell us which and why, and {{ params.owner_name }} will decide whether to report the month without it or hold it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
