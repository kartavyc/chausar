---
id: month-report
title: The monthly settlement and margin report
channel: email
audience: client
purpose: The deliverable. One report for one seller's month on one marketplace, worked out in code from their files, with the rows behind every finding and every product margin.
subject: "{{ client.business_name }}: {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}}, {{ month(fields.month) }}, settlement and margins"
approval: always
variables: [fields, params, client, findings, tax_findings, other_findings, margins, costed, totals, more, today]
---
Hello {{ client.contact_name? }},

This is your {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}} month of {{ month(fields.month) }}, worked out in code from the files you sent. Every figure comes from the rows named beside it. The three things to act on come first, the detail after.

Three things first

1. Money you have not received. {{#if fields.orders_unpaid > 0}}{{ fields.orders_unpaid }} shipped {{#if fields.orders_unpaid == 1}}order has{{else}}orders have{{/if}} no payment at all, though the waiting time has passed: {{ money(fields.bridge_unpaid) }} by your fee card.{{else}}Every shipped order past its waiting time has been paid.{{/if}}{{#if fields.orders_waiting > 0}} {{ fields.orders_waiting }} more {{#if fields.orders_waiting == 1}}is{{else}}are{{/if}} still inside the waiting time and should bring {{ money(fields.not_due_expected) }} when paid.{{/if}}
2. What to raise with {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}}. Against your fee card, the payments are {{ money(fields.expected_total - fields.settled_total) }} short in all{{#if fields.bridge_tax != 0}}, {{ money(fields.bridge_tax) }} of it tax collected at source for your CA to look at, the rest{{/if}} in these items:
{{#each findings}}   - {{ item.fields.headline }}: {{ money(item.fields.amount) }}
{{/each}}{{#if more.claims_count > 0}}   - and {{ more.claims_count }} smaller {{#if more.claims_count == 1}}item{{else}}items{{/if}}, {{ money(more.claims_amount) }} together. Reply and we will send every one with its rows.
{{/if}}{{#if len(other_findings) > 0}}   Also in the files, but not part of that figure:
{{#each other_findings}}   - {{ item.fields.headline }}: {{ money(item.fields.amount) }}
{{/each}}{{#if more.other_count > 0}}   - and {{ more.other_count }} smaller {{#if more.other_count == 1}}item{{else}}items{{/if}}, {{ money(more.other_amount) }} together.
{{/if}}{{/if}}3. What reached your bank. {{ money(fields.payouts_total - fields.closing_gap) }} of the {{ money(fields.payouts_total) }} paid out reached your bank. {{#if fields.closing_gap > 0}}{{ money(fields.closing_gap) }} did not, or came short.{{else}}Nothing is missing.{{/if}} {{#if fields.bank_unexplained > 0}}Credits in your bank that tie to no payout: {{ money(fields.bank_unexplained) }}.{{/if}}

The detail

What {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}} should have paid, and what it paid

We read {{ fields.orders_count }} orders: {{ fields.orders_paid }} with payments{{#if fields.orders_unpaid > 0}}, {{ fields.orders_unpaid }} shipped and not paid{{/if}}{{#if fields.orders_waiting > 0}}, {{ fields.orders_waiting }} shipped and still inside the waiting time{{/if}}{{#if fields.orders_cancelled > 0}}, {{ fields.orders_cancelled }} cancelled (cancelled orders are in none of the figures){{/if}}{{#if fields.orders_in_transit > 0}}, {{ fields.orders_in_transit }} not yet shipped{{/if}}.

- Going by your fee card, the orders that have had time to be paid should have brought {{ money(fields.expected_total) }}.
- {{#if fields.marketplace == 'amazon'}}Amazon{{else}}Flipkart{{/if}} paid {{ money(fields.settled_total) }}.
{{#if fields.expected_total >= fields.settled_total}}- That is {{ money(fields.expected_total - fields.settled_total) }} less than the card says. It is made up of these lines:
{{else}}- That is {{ money(fields.settled_total - fields.expected_total) }} more than the card says. Of the lines below, the ones that fall short are:
{{/if}}{{#if fields.bridge_unpaid != 0}}  - orders not paid at all: {{ money(fields.bridge_unpaid) }}
{{/if}}{{#if fields.bridge_fee != 0}}  - fees above your fee card (a fee charged twice shows here), with the GST on them: {{ money(fields.bridge_fee) }}
{{/if}}{{#if fields.bridge_tax != 0}}  - tax collected at source above your rate: {{ money(fields.bridge_tax) }}
{{/if}}{{#if fields.bridge_unknown != 0}}  - payment rows for {{ fields.unmatched_lines }} {{#if fields.unmatched_lines == 1}}order{{else}}orders{{/if}} we do not have: {{ money(fields.bridge_unknown) }}
{{/if}}  - Not explained by any finding: {{ money(fields.bridge_not_explained) }}
{{#if fields.orders_without_card > 0}}- Both totals include {{ money(fields.unchecked_total) }} paid on {{ fields.orders_without_card }} {{#if fields.orders_without_card == 1}}order{{else}}orders{{/if}} whose product is not on your fee card. They are taken as paid, because there is no card to check them against.
{{/if}}{{#if fields.orders_waiting > 0}}- Left out of both totals: {{ fields.orders_waiting }} {{#if fields.orders_waiting == 1}}order{{else}}orders{{/if}} still inside the waiting time. By your fee card {{#if fields.orders_waiting == 1}}it{{else}}they{{/if}} should bring {{ money(fields.not_due_expected) }} when paid.
{{/if}}- The payouts announced are {{ money(fields.payouts_total) }}{{#if fields.settled_total > fields.payouts_total}}, which is {{ money(fields.settled_total - fields.payouts_total) }} less than the payment rows add to{{/if}}.

Each item to raise, with the rows behind it

{{#if len(findings) == 0}}Nothing this month: every order that should have been paid was, and no fee was above your fee card.
{{else}}{{#each findings}}- {{ item.fields.headline }}: {{ money(item.fields.amount) }}. {{ item.fields.explanation }}{{#if item.fields.line_refs}} Rows: {{ item.fields.line_refs }}.{{/if}}
{{/each}}{{#if more.claims_count > 0}}- and {{ more.claims_count }} smaller {{#if more.claims_count == 1}}item{{else}}items{{/if}}, {{ money(more.claims_amount) }} together, which this message leaves out so that it can be read. Reply and we will send every one with its rows.
{{/if}}{{/if}}{{#if len(other_findings) > 0}}
Also in the files, outside that difference

{{#each other_findings}}- {{ item.fields.headline }}: {{ money(item.fields.amount) }}. {{ item.fields.explanation }}{{#if item.fields.line_refs}} Rows: {{ item.fields.line_refs }}.{{/if}}
{{/each}}{{#if more.other_count > 0}}- and {{ more.other_count }} smaller {{#if more.other_count == 1}}item{{else}}items{{/if}}, {{ money(more.other_amount) }} together.
{{/if}}{{/if}}{{#if len(tax_findings) > 0}}
For your CA to look at

The tax collected at source differs from the rate your CA gave us on these orders. This is information from the files, not a claim, and we neither file nor advise on tax.

{{#each tax_findings}}- {{ item.fields.headline }}: {{ money(item.fields.amount) }}. {{ item.fields.explanation }}
{{/each}}{{#if more.tax_count > 0}}- and {{ more.tax_count }} smaller {{#if more.tax_count == 1}}difference{{else}}differences{{/if}}, {{ money(more.tax_amount) }} together.
{{/if}}
{{/if}}Tax collected at source in the payment rows: {{ money(totals.tcs) }}. Tax deducted at source: {{ money(totals.tds) }}. Your CA ties these to your returns.

What each product earns

{{#each margins}}- {{#if item.fields.product_name}}{{ item.fields.product_name }} ({{ item.fields.sku }}){{else}}{{ item.fields.sku }}{{/if}}: {{ item.fields.units_sold }} sold and paid, {{ item.fields.units_returned }} returned{{#if item.fields.units_lost > 0}} ({{ item.fields.units_lost }} not back with you){{/if}}{{#if item.fields.units_unpaid > 0}}, {{ item.fields.units_unpaid }} shipped and not paid ({{ item.fields.unpaid_orders }}){{/if}}{{#if item.fields.units_waiting > 0}}, {{ item.fields.units_waiting }} shipped and still inside the waiting time ({{ item.fields.waiting_orders }}){{/if}}.{{#if item.fields.units_unpaid > 0}} Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted.{{else}}{{#if item.fields.units_waiting > 0}} Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted.{{/if}}{{/if}} Taxable revenue after returns {{ money(item.fields.revenue) }}, fees {{ money(item.fields.fees) }}, advertising {{ money(item.fields.ads) }}, left after both {{ money(item.fields.contribution) }}.{{#if item.fields.cost_missing}} No product cost on file, so no margin is shown.{{else}} Product cost {{ money(item.fields.product_cost) }}, margin {{ money(item.fields.margin) }}, {{ item.fields.margin_bps / 100 }} percent of revenue.{{/if}} Orders: {{ item.fields.order_ids }}.
{{/each}}
Together the products left {{ money(sum(margins, 'fields.contribution')) }} after fees and advertising{{#if len(costed) > 0}}, and the products with a cost on file earned a margin of {{ money(sum(costed, 'fields.margin')) }}{{/if}}.

Margin here is before income tax. GST on sales is taken out of revenue, and GST on marketplace fees counts as a cost only if you told us you do not claim input credit on it. Tax collected and deducted at source is shown above and is not a cost.

If you would like every order's own line, reply and we will send the order table as a spreadsheet. If any finding has an explanation, such as a cash order or a claim you already raised, tell us the order and we will note it. When money comes back on a finding, tell us the amount, the date and the marketplace's reference.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
