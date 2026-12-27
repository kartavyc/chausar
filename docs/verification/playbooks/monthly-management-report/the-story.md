# An accountant introduces a manufacturer, and the desk reports the manufacturer’s first month

Scenario `the-story` (tests/the-story.yaml), 56 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. A monthly report from your clients' trial balances

- Story date: 2026-12-17 16:50
- To: sameer@kulkarni-co.example
- From: con_desk
- About: mm_firm Kulkarni and Co
- Purpose: partnership
- Prepared by: step 1: the workflow find-firms ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sameer Kulkarni,
>
> I came across Kulkarni and Co through your firm’s website, which lists monthly accounting for manufacturers in Bhosari and Chakan. I run Clearbook Monthly in Pune. Each month we take a business's trial balance as the software exports it, check in code that it balances and agrees row by row, and send the owner one report: the month's profit and loss with last month beside it, the margins, the largest expenses, cash, what is owed to and by them, and how each bank ledger compares with the bank statement balance.
>
> Every figure in the report names its row in the trial balance, and it says it is management information and unaudited. We do not keep books, audit, file returns or advise on tax, and we never log in to anyone's software.
>
> If one of your clients would like to see their numbers each month without asking you for them, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
>
> This is the only note we will send you. If you would rather not hear from us at all, reply "stop".

---

## 2. Kulkarni and Co suggested we write about your monthly numbers

- Story date: 2026-12-17 17:00
- To: anita@joshi-auto.example
- From: con_desk
- About: mm_client Joshi Auto Components
- Purpose: sales
- Prepared by: step 5: the scenario chose "write" at firm-replies's step agree in place of the owner (a test choice, not the owner's)
- Released by: step 6: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Joshi,
>
> Sameer Kulkarni at Kulkarni and Co suggested I write to you. I run Clearbook Monthly in Pune, and we prepare a monthly report for businesses like Joshi Auto Components from the trial balance their accountant already keeps.
>
> You send us the trial balance as your software exports it, and we send you one report: the month's profit and loss with last month beside it, your margins, the largest expenses, cash, what is owed to and by you, and how each bank ledger compares with the balance on your bank statement. Each figure names its row in your file, and the report says it is management information and unaudited.
>
> If that would help, reply with which accounting software you keep your books in, who keeps them, whether they are up to date to the end of each month, and whether a trial balance could be sent to us in the first days of the next month. If your books are months behind, or you are looking for an audit or tax advice, we are not the right desk.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
>
> If you would prefer not to hear from us, reply "stop" and nothing more will be sent.

---

## 3. What you would get each month

- Story date: 2026-12-18 10:10
- To: anita@joshi-auto.example
- From: con_desk
- About: mm_client Joshi Auto Components
- Purpose: reply
- Prepared by: step 9: the scenario chose "send" at client-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Joshi,
>
> Thank you for telling us about Joshi Auto Components, whose books are kept in Tally. This is what we would do.
>
> 1. Each month you send your trial balance as you export it and, if you want the bank check, a short list with the balance your bank statement shows for each bank ledger. The first time, we show you how each file's columns will be read, with your own rows beside them. After that a file whose columns have changed, that cannot be opened, that names another business or that we already have is not read, and we tell you why.
> 2. We check that the trial balance balances and that for every ledger the opening balance plus debits less credits is its closing balance. If it does not, we do not report on it; we tell you.
> 3. You get one report that begins by saying it is management information and unaudited. It has the month's profit and loss, with last month beside it once we have reported a month, your gross and net margin, your largest expenses, the ledgers that moved most, and cash, receivables and payables as your ledgers hold them.
> 4. Each bank ledger is compared with the balance you send, and anything that does not agree, a balance sitting in suspense, a cash ledger below nothing or an opening balance that differs from last month's closing is listed as a question to you with its row. We do not guess what the reason is.
>
> We do not keep books, audit, certify, file returns, give tax or investment advice, or log in to your software or your bank. We cannot change, leave out or present a figure differently for a bank or an investor. Receivables and payables are shown as the ledgers hold them, not by invoice or age, and there are no budgets or comparison with last year in this version.
>
> Price
>
> ₹4,000 a month.
>
> For the month you start and the month you leave, the fee is charged only for the days we work for you.
>
> We cannot tell you in advance what a month will show; in a month where everything agrees the report says so. If you would like to go ahead, reply and say so.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
>
> If you would rather not hear from us again, reply "stop".

---

## 4. Getting started: five questions and your first files

- Story date: 2026-12-18 10:20
- To: anita@joshi-auto.example
- From: con_desk
- About: mm_client Joshi Auto Components
- Purpose: reply
- Prepared by: step 11: anita@joshi-auto.example wrote back
- Released by: step 12: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Joshi,
>
> Thank you for going ahead. To start, please reply to this email with an answer to each of these:
>
> 1. Who should receive the monthly report?
> 2. What name is printed at the top of your trial balance? A file that names another business is not read.
> 3. Will you also send the balances on your bank statements each month, so each bank ledger can be compared with them? Yes or no.
> 4. Which past month would you like us to report first, for example 2026-11?
> 5. What is your business address, as it should appear on our invoices to you?
>
> For that month, please also send these files as you export them, without changing them:
>
> - your trial balance for the month, with one row for each ledger, the group it sits in, the opening balance, the debits and credits of the month and the closing balance, each as a debit and a credit column,
> - if you answered yes to question 3, a short sheet with the name of each bank ledger exactly as your books call it and the balance your bank statement shows on the last day of the month.
>
> We never ask for your login or your password, for your accounting software or for your bank. You export the files yourself.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly

---

## 5. Joshi Auto Components: management report for November 2026

- Story date: 2026-12-19 12:10
- To: anita@joshi-auto.example
- From: con_desk
- About: mm_month Joshi Auto Components 2026-11
- Purpose: service
- Prepared by: step 34: the workflow close-month ran
- Released by: step 35: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Joshi,
>
> Management information, unaudited. This is November 2026, worked out in code from the files you sent: trial-balance-nov.csv, your trial balance (24 ledgers), and bank-balances-nov.csv, your bank balances. It is not an audit and certifies nothing. Each figure names the row of your file it comes from.
>
> What we need you to answer
>
> 2 things need an answer from you. We have not guessed a reason for any of them.
> - A balance sits in suspense: Suspense A/c: the ledger "Suspense A/c" holds ₹4,500 as a debit at the month end, which means entries were booked without being placed. Trial balance row 18.
> - Bank does not agree with the books: HDFC Current A/c 5521: the books show ₹7,02,000, the bank statement balance you sent is ₹6,89,500, a difference of ₹12,500 which is more than the ₹100 allowed. Trial balance row 7; bank balances row 2.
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
> - HDFC Current A/c 5521: books ₹7,02,000, bank statement ₹6,89,500, difference ₹12,500.
> - Cosmos Bank A/c 0318: books ₹1,88,000, bank statement ₹1,88,000, difference ₹0.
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

## 6. Clearbook Monthly: invoice INV/2026-27/0001 for December 2026

- Story date: 2027-01-04 10:10
- To: anita@joshi-auto.example
- From: con_desk
- About: mm_client Joshi Auto Components
- Purpose: service
- Prepared by: step 53: the workflow monthly-billing ran
- Released by: step 54: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Joshi,
>
> Attached as a PDF is our invoice INV/2026-27/0001 for December 2026, dated 4 January 2027, to be paid by 11 January 2027.
>
> What it charges:
> - ₹1,677.42 for Monthly management report, 13 of 31 days (19 December 2026 to 31 December 2026)
>
> ₹1,677.42 in all, with no GST added.
>
> The reports we sent you in December 2026, counted from our own records:
>
> - November 2026, report of 19 December 2026
>
> To pay: Clearbook Monthly, UPI clearbook@okhdfcbank. Please quote INV/2026-27/0001 when you do.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
