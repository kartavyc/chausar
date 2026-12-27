# The same trial balance comes twice, and two clients send trial balances with the same ledgers

Scenario `same-file-twice` (tests/same-file-twice.yaml), 34 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Pawar Castings: management report for November 2026

- Story date: 2027-01-11 12:20
- To: reshma@pawarcast.example
- From: con_desk
- About: mm_month Pawar Castings 2026-11
- Purpose: service
- Prepared by: step 19: the workflow close-month ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Reshma Pawar,
>
> Management information, unaudited. This is November 2026, worked out in code from the files you sent: trial-balance-nov.csv, your trial balance (24 ledgers). It is not an audit and certifies nothing. Each figure names the row of your file it comes from.
>
> What we need you to answer
>
> One thing needs an answer from you. We have not guessed a reason for any of them.
> - A balance sits in suspense: Suspense A/c: the ledger "Suspense A/c" holds ₹4,500 as a debit at the month end, which means entries were booked without being placed. Trial balance row 18.
>
> The month's profit and loss
>
> - Sales and direct income: ₹11,50,000
> - Cost of sales (purchases and direct expenses): ₹5,65,000
> - Gross profit: ₹5,85,000
> - Other income: ₹3,000
> - Indirect expenses: ₹2,75,750
> - Net profit for the month: ₹3,12,250
>
> Ratios
>
> - Gross margin: 50.9% of sales (gross profit ₹5,85,000 on sales of ₹11,50,000).
> - Net margin: 27.2% of sales (net profit ₹3,12,250).
> - Indirect expenses: 24.0% of sales (₹2,75,750).
> - Cash and bank at the month end, as the books show it: ₹9,20,750.
> - Owed to you by customers, as the ledgers show it (not aged): ₹14,40,000.
> - Owed by you to suppliers, as the ledgers show it (not aged): ₹9,78,000.
>
> The largest expenses
>
> Direct and indirect expense ledgers, not purchases:
> - Salaries: ₹2,10,000, 69.8% of these expenses (Trial balance row 25).
> - Rent: ₹40,000, 13.3% of these expenses (Trial balance row 26).
> - Freight Inward: ₹25,000, 8.3% of these expenses (Trial balance row 23).
> - Electricity: ₹18,500, 6.2% of these expenses (Trial balance row 27).
> - Office Expenses: ₹7,250, 2.4% of these expenses (Trial balance row 28).
>
> What moved since last month
>
> There is no earlier month on this desk, so there is nothing to compare with.
>
> Your bank ledgers
>
> You did not send bank balances, so the bank ledgers were not compared with your statements.
>
> Behind each line of the profit and loss
>
> - Sales and direct income, Sales - Domestic: ₹10,00,000 (Trial balance row 20)
> - Sales and direct income, Sales - Export: ₹1,50,000 (Trial balance row 21)
> - Purchases, Purchases - Raw Material: ₹6,00,000 (Trial balance row 22)
> - Direct expenses, Freight Inward: ₹25,000 (Trial balance row 23)
> - Direct expenses, Stock Adjustment: -₹60,000 (Trial balance row 24)
> - Other income, Interest Received: ₹3,000 (Trial balance row 29)
> - Indirect expenses, Salaries: ₹2,10,000 (Trial balance row 25)
> - Indirect expenses, Rent: ₹40,000 (Trial balance row 26)
> - Indirect expenses, Electricity: ₹18,500 (Trial balance row 27)
> - Indirect expenses, Office Expenses: ₹7,250 (Trial balance row 28)
>
> How the figures tie
>
> - The trial balance balances: debits of the month ₹37,26,250 and credits ₹37,26,250; opening ₹1,17,41,000 on both sides; closing ₹1,35,42,000 on both sides.
> - Every one of its 24 ledgers is on one line of this report, once, and for each ledger the opening balance plus debits less credits is its closing balance.
> - Net profit ₹3,12,250 is sales ₹11,50,000 less cost of sales ₹5,65,000, plus other income ₹3,000, less indirect expenses ₹2,75,750.
>
> What we could not check
>
> - There is no earlier month on this desk, so nothing is compared with last month.
> - You did not send bank balances, so the bank ledgers are not compared with your bank statements.
> - Money owed to you and by you is shown as the ledgers hold it. It is not listed by invoice or by age.
> - Stock is shown as booked. Nothing here counts or values stock.
> - Budgets, last year and the GST and TDS dues are not part of this report.
> - The trial balance names your business, so it is yours.
> - Each ledger is placed on a line by the group it sits in. If a group is placed wrongly in your books, the line is wrong.
>
> If an item has an explanation, such as an entry booked in the wrong month, reply and tell us and we will note it. We do not keep books, audit, file returns or give tax or investment advice; every figure here is what your own trial balance says, for you and your accountant to read.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly

---

## 2. Kale Fabrication: management report for November 2026

- Story date: 2027-01-11 12:20
- To: vinay@kalefab.example
- From: con_desk
- About: mm_month Kale Fabrication 2026-11
- Purpose: service
- Prepared by: step 19: the workflow close-month ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Vinay Kale,
>
> Management information, unaudited. This is November 2026, worked out in code from the files you sent: trial-balance-nov.csv, your trial balance (24 ledgers). It is not an audit and certifies nothing. Each figure names the row of your file it comes from.
>
> What we need you to answer
>
> One thing needs an answer from you. We have not guessed a reason for any of them.
> - A balance sits in suspense: Suspense A/c: the ledger "Suspense A/c" holds ₹4,500 as a debit at the month end, which means entries were booked without being placed. Trial balance row 18.
>
> The month's profit and loss
>
> - Sales and direct income: ₹11,50,000
> - Cost of sales (purchases and direct expenses): ₹5,65,000
> - Gross profit: ₹5,85,000
> - Other income: ₹3,000
> - Indirect expenses: ₹2,75,750
> - Net profit for the month: ₹3,12,250
>
> Ratios
>
> - Gross margin: 50.9% of sales (gross profit ₹5,85,000 on sales of ₹11,50,000).
> - Net margin: 27.2% of sales (net profit ₹3,12,250).
> - Indirect expenses: 24.0% of sales (₹2,75,750).
> - Cash and bank at the month end, as the books show it: ₹9,20,750.
> - Owed to you by customers, as the ledgers show it (not aged): ₹14,40,000.
> - Owed by you to suppliers, as the ledgers show it (not aged): ₹9,78,000.
>
> The largest expenses
>
> Direct and indirect expense ledgers, not purchases:
> - Salaries: ₹2,10,000, 69.8% of these expenses (Trial balance row 25).
> - Rent: ₹40,000, 13.3% of these expenses (Trial balance row 26).
> - Freight Inward: ₹25,000, 8.3% of these expenses (Trial balance row 23).
> - Electricity: ₹18,500, 6.2% of these expenses (Trial balance row 27).
> - Office Expenses: ₹7,250, 2.4% of these expenses (Trial balance row 28).
>
> What moved since last month
>
> There is no earlier month on this desk, so there is nothing to compare with.
>
> Your bank ledgers
>
> You did not send bank balances, so the bank ledgers were not compared with your statements.
>
> Behind each line of the profit and loss
>
> - Sales and direct income, Sales - Domestic: ₹10,00,000 (Trial balance row 20)
> - Sales and direct income, Sales - Export: ₹1,50,000 (Trial balance row 21)
> - Purchases, Purchases - Raw Material: ₹6,00,000 (Trial balance row 22)
> - Direct expenses, Freight Inward: ₹25,000 (Trial balance row 23)
> - Direct expenses, Stock Adjustment: -₹60,000 (Trial balance row 24)
> - Other income, Interest Received: ₹3,000 (Trial balance row 29)
> - Indirect expenses, Salaries: ₹2,10,000 (Trial balance row 25)
> - Indirect expenses, Rent: ₹40,000 (Trial balance row 26)
> - Indirect expenses, Electricity: ₹18,500 (Trial balance row 27)
> - Indirect expenses, Office Expenses: ₹7,250 (Trial balance row 28)
>
> How the figures tie
>
> - The trial balance balances: debits of the month ₹37,26,250 and credits ₹37,26,250; opening ₹1,17,41,000 on both sides; closing ₹1,35,42,000 on both sides.
> - Every one of its 24 ledgers is on one line of this report, once, and for each ledger the opening balance plus debits less credits is its closing balance.
> - Net profit ₹3,12,250 is sales ₹11,50,000 less cost of sales ₹5,65,000, plus other income ₹3,000, less indirect expenses ₹2,75,750.
>
> What we could not check
>
> - There is no earlier month on this desk, so nothing is compared with last month.
> - You did not send bank balances, so the bank ledgers are not compared with your bank statements.
> - Money owed to you and by you is shown as the ledgers hold it. It is not listed by invoice or by age.
> - Stock is shown as booked. Nothing here counts or values stock.
> - Budgets, last year and the GST and TDS dues are not part of this report.
> - The trial balance names your business, so it is yours.
> - Each ledger is placed on a line by the group it sits in. If a group is placed wrongly in your books, the line is wrong.
>
> If an item has an explanation, such as an entry booked in the wrong month, reply and tell us and we will note it. We do not keep books, audit, file returns or give tax or investment advice; every figure here is what your own trial balance says, for you and your accountant to read.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
