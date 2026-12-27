---
id: proposal
title: Proposal
channel: email
audience: prospect
purpose: What the desk would do each month for a business that described its books, and what it costs, at the owner's price.
subject: "What you would get each month"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.business_name }}{{#if fields.software}}, whose books are kept in {{ fields.software }}{{/if}}. This is what we would do.

1. Each month you send your trial balance as you export it and, if you want the bank check, a short list with the balance your bank statement shows for each bank ledger. The first time, we show you how each file's columns will be read, with your own rows beside them. After that a file whose columns have changed, that cannot be opened, that names another business or that we already have is not read, and we tell you why.
2. We check that the trial balance balances and that for every ledger the opening balance plus debits less credits is its closing balance. If it does not, we do not report on it; we tell you.
3. You get one report that begins by saying it is management information and unaudited. It has the month's profit and loss, with last month beside it once we have reported a month, your gross and net margin, your largest expenses, the ledgers that moved most, and cash, receivables and payables as your ledgers hold them.
4. Each bank ledger is compared with the balance you send, and anything that does not agree, a balance sitting in suspense, a cash ledger below nothing or an opening balance that differs from last month's closing is listed as a question to you with its row. We do not guess what the reason is.

We do not keep books, audit, certify, file returns, give tax or investment advice, or log in to your software or your bank. We cannot change, leave out or present a figure differently for a bank or an investor. Receivables and payables are shown as the ledgers hold them, not by invoice or age, and there are no budgets or comparison with last year in this version.

Price

{{ money(params.monthly_fee) }} a month.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The monthly fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

We cannot tell you in advance what a month will show; in a month where everything agrees the report says so. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
