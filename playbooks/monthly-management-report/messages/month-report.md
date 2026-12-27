---
id: month-report
title: The month's report
channel: email
audience: client
purpose: One month's management report worked out in code from the client's trial balance and bank balances. It says it is unaudited, puts the questions for the client first, then the profit and loss with last month beside it, the ratios, the largest expenses, what moved, the bank comparison, every ledger behind every line with its row, how the figures tie, and what could not be checked.
subject: "{{ client.business_name }}: management report for {{ month(fields.month) }}"
approval: always
variables: [fields, params, client, r]
---
Hello {{ client.contact_name? }},

Management information, unaudited. This is {{ month(fields.month) }}, worked out in code from the files you sent: {{ fields.tb_file }}, your trial balance ({{ fields.ledgers_count }} ledgers){{#if fields.has_bank}}, and {{ fields.bank_file }}, your bank balances{{/if}}. It is not an audit and certifies nothing. Each figure names the row of your file it comes from.

What we need you to answer

{{#if fields.exceptions_count > 0}}{{ r.head_ask }} We have not guessed a reason for any of them.
{{#each r.ask}}- {{ item }}
{{/each}}{{else}}Nothing needs an answer from you this month.
{{/if}}
The month's profit and loss

{{#each r.pl}}- {{ item }}
{{/each}}
Ratios

{{#each r.kpi}}- {{ item }}
{{/each}}
The largest expenses

{{#if len(r.top) > 0}}Direct and indirect expense ledgers, not purchases:
{{#each r.top}}- {{ item }}
{{/each}}{{else}}No direct or indirect expense ledger has a balance for the month.
{{/if}}
What moved since last month

{{#if r.has_prev}}{{#if len(r.changed) > 0}}The ledgers of the profit and loss that moved most against {{ r.prev_words }}:
{{#each r.changed}}- {{ item }}
{{/each}}{{else}}No ledger of the profit and loss moved against {{ r.prev_words }}.
{{/if}}{{else}}There is no earlier month on this desk, so there is nothing to compare with.
{{/if}}
Your bank ledgers

{{#if fields.has_bank}}{{#each r.bank}}- {{ item }}
{{/each}}{{else}}You did not send bank balances, so the bank ledgers were not compared with your statements.
{{/if}}
Behind each line of the profit and loss

{{#each r.detail}}- {{ item }}
{{/each}}
How the figures tie

{{#each r.tie}}- {{ item }}
{{/each}}
What we could not check

{{#each r.unchecked}}- {{ item }}
{{/each}}
If an item has an explanation, such as an entry booked in the wrong month, reply and tell us and we will note it. We do not keep books, audit, file returns or give tax or investment advice; every figure here is what your own trial balance says, for you and your accountant to read.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
