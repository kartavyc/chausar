---
id: proposal
title: Proposal
channel: email
audience: prospect
purpose: What the desk would do for a seller who described their business, and what it costs, at the owner's prices.
subject: "What we would do with your marketplace files each month"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about your business. You get about {{ fields.monthly_orders }} orders a month{{#if fields.marketplaces_text}} on {{ fields.marketplaces_text }}{{/if}}. Here is what we would do.

1. You send us, for each month, the files as you download them: the marketplace's settlement report, your orders report, your returns report and your bank statement, plus your advertising spend by product if you advertise. A file that does not fit how we were shown to read it is refused whole, with the rows and the reason, and nothing from it is kept. A file we already have is not read twice.
2. Once, you send your fee card for each product and what one unit of each costs you to land.
3. Every order is matched in code to its settlement rows, its payout and its bank credit. We list what was never paid, what was charged above your fee card, returns that were refunded but did not come back, and tax collected at source that differs from the rate your CA gave us.
4. You get the margin of each product after fees, returns, advertising and your cost, and a product with no cost on file is shown without a margin rather than a guess.
5. Each figure in the report lists the rows it was worked out from, so you or your CA can check it.

We do not file returns, give tax advice, log in to your account or raise claims for you. You raise the findings you choose with the marketplace; when money comes back, you tell us with the marketplace's reference.

Price

{{ money(params.monthly_fee) }} a month{{#if params.success_share > 0}}, plus {{ params.success_share }} percent of the money you actually get back on findings we listed, counted only when you record it with its reference{{/if}}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to our charges.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the monthly fee is charged only for the days we work for you.{{else}}The monthly fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

We cannot tell you in advance what a month will turn up; some months nothing is wrong, and the report says so. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
