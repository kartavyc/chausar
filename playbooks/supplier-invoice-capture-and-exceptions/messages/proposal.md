---
id: proposal
title: Proposal
channel: email
audience: prospect
purpose: What the desk would do each month for a business that described its purchases, and what it costs, at the owner's prices.
subject: "What we would check in your supplier invoices each month"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.business_name }}. You book about {{ fields.monthly_invoices }} supplier invoices a month{{#if fields.software}} in {{ fields.software }}{{/if}}. This is what we would do.

1. Each month you send three files as you download them: your purchase register for the month, the GSTR-2B for the month, and, if you want the list of old bills, your payables list. The first time, we show you how each file's columns will be read, with your own rows beside them. After that a file whose columns have changed, that cannot be opened or that we already have is not read, and we tell you why.
2. Every invoice in your register is compared with the GSTR-2B by the supplier's GSTIN and the invoice number. A number written differently, such as SAT/01187 and SAT-1187, is still matched.
3. You get one report with the invoices your suppliers have not filed, the invoices in the GSTR-2B that you have not booked, lines keyed twice, invoices you already booked in an earlier month, GSTINs that do not check out, invoices whose figures do not add up and tax types that do not fit the two states. Each item names the row of your file.
4. The difference between the tax in your register and in the GSTR-2B is explained in lines that add up to it, with anything left over shown as its own line.
5. If you send your payables list, bills still unpaid that are past or nearing the number of days your CA gives us are listed with the date each reaches it.

We do not type in bills from photos or PDFs, file returns, decide on credit, give tax advice, log in to the GST portal or write to your suppliers. Credit notes and debit notes are not checked yet.

Price

{{ money(params.monthly_fee) }} a month{{#if params.per_invoice_fee > 0}}, plus {{ money(params.per_invoice_fee) }} for each supplier invoice in a month's register, counted once however many tax rates it carries and billed with the month in which we send that month's report{{/if}}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to our charges.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the monthly fee is charged only for the days we work for you.{{else}}The monthly fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

We cannot tell you in advance what a month will show; in a clean month the report says so. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
