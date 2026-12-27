# A practitioner introduces a seller, and the desk delivers the seller's first month

Scenario `the-story` (tests/the-story.yaml), 91 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. A monthly settlement check for your marketplace sellers

- Story date: 2026-12-16 15:50
- To: mandar@bhidejain-tax.example
- From: con_desk
- About: ss_practitioner Bhide and Jain Tax Consultants
- Purpose: partnership
- Prepared by: step 1: the workflow find-practitioners ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mandar Bhide,
>
> I found Bhide and Jain Tax Consultants through your firm's website, which lists GST returns for online sellers on Amazon and Flipkart. I run Tallyfold Seller Desk, a small desk in Pune that reads a marketplace seller's settlement, orders, payout and bank files each month and shows, row by row, which orders were paid, what was charged above the seller's own fee card, and what each product really earns.
>
> You may know the pattern: a client sends a year of payout statements at filing time and nobody can say whether they add up. We do the matching in code from the files the seller exports, and every figure in the report points to the rows it came from. We do not file returns, give tax advice or log in to a seller's account.
>
> If a client of yours would find that useful, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
>
> This is the only note we will send you. If you would rather not hear from us at all, reply "stop".

---

## 2. Bhide and Jain Tax Consultants suggested we write about your marketplace payouts

- Story date: 2026-12-16 16:00
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_seller Kaveri Home Goods
- Purpose: sales
- Prepared by: step 4: the scenario chose "write" at practitioner-replies's step agree in place of the owner (a test choice, not the owner's)
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kaveri Menon,
>
> Mandar Bhide at Bhide and Jain Tax Consultants suggested I write to you. I run Tallyfold Seller Desk, a small desk in Pune that checks marketplace payouts for sellers like Kaveri Home Goods.
>
> Each month you export the settlement, orders and payout reports from your seller account and your bank statement, and we match every order to its payout and its bank credit. You get one report: what was paid, what was underpaid or charged above your own fee card, and what each of your products earns after fees, returns and advertising. Every figure points to the rows behind it, and we never ask for your login.
>
> If that would help, reply with roughly how many orders you get in a month, which marketplaces you sell on, and whether you can export the reports yourself. If your sales are mixed with cash sales in the same books, or you need someone to file your returns, we are not the right desk.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
>
> If you would rather not hear from us again, reply "stop" and we will not write again.

---

## 3. What we would do with your marketplace files each month

- Story date: 2026-12-17 10:10
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_seller Kaveri Home Goods
- Purpose: reply
- Prepared by: step 8: the scenario chose "send" at seller-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 9: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kaveri Menon,
>
> Thank you for telling us about your business. You get about 640 orders a month on Amazon. Here is what we would do.
>
> 1. You send us, for each month, the files as you download them: the marketplace's settlement report, your orders report, your returns report and your bank statement, plus your advertising spend by product if you advertise. A file that does not fit how we were shown to read it is refused whole, with the rows and the reason, and nothing from it is kept. A file we already have is not read twice.
> 2. Once, you send your fee card for each product and what one unit of each costs you to land.
> 3. Every order is matched in code to its settlement rows, its payout and its bank credit. We list what was never paid, what was charged above your fee card, returns that were refunded but did not come back, and tax collected at source that differs from the rate your CA gave us.
> 4. You get the margin of each product after fees, returns, advertising and your cost, and a product with no cost on file is shown without a margin rather than a guess.
> 5. Each figure in the report lists the rows it was worked out from, so you or your CA can check it.
>
> We do not file returns, give tax advice, log in to your account or raise claims for you. You raise the findings you choose with the marketplace; when money comes back, you tell us with the marketplace's reference.
>
> Price
>
> ₹9,000 a month, plus 10 percent of the money you actually get back on findings we listed, counted only when you record it with its reference. GST of 18 percent is added to our charges.
>
> For the month you start and the month you leave, the monthly fee is charged only for the days we work for you.
>
> We cannot tell you in advance what a month will turn up; some months nothing is wrong, and the report says so. If you would like to go ahead, reply and say so.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
>
> If you would rather not hear from us again, reply "stop".

---

## 4. Getting started: four questions and your first files

- Story date: 2026-12-17 10:20
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_seller Kaveri Home Goods
- Purpose: reply
- Prepared by: step 10: kaveri@kaverihome.example wrote back
- Released by: step 11: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kaveri Menon,
>
> Thank you for going ahead. To start, please reply to this email with an answer to each of these:
>
> 1. Who should receive the monthly report?
> 2. Which marketplace are your first files from, amazon or flipkart?
> 3. Do you claim input credit on the GST that the marketplace's fees carry, yes or no? Your CA will know.
> 4. Who files your GST returns?
>
> Please also send:
>
> - Your fee card as a spreadsheet: for each product, the marketplace's commission as a percentage (write 15, 15% or 15.5), the fixed fee, the shipping fee, the reverse shipping fee and the GST on fees as a percentage. A percentage we cannot read with certainty, such as 0.15 or fifteen, is asked about, never guessed.
> - What one unit of each product costs you to land.
> - For the month you would like first, the settlement report (flat file, version 2), the orders report, the returns report and your bank statement, each as you downloaded it. The bank statement should run to the tenth of the following month. Please leave out buyers' names and addresses; we do not need them and do not keep them.
>
> We never ask for your login or your password. You export the files yourself.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 5. Amazon, November 2026: files still needed

- Story date: 2026-12-18 10:10
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_month 2026-11
- Purpose: service
- Prepared by: step 54: the workflow close-month ran
- Released by: step 55: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kaveri Menon,
>
> To reconcile November 2026 on Amazon we are still waiting for:
>
> - your bank statement, running to the tenth of the following month
>
> They were due on 10 December 2026. Please download the reports from your seller account, and the statement from your bank, and reply with each as it is; we read the file you send, with a layout the owner confirms with you. Until all of them are here we will not report the month, because a report with a file missing would show payouts without orders or orders without payouts.
>
> If you cannot get one of them, tell us which and why, and Isha Kulkarni will decide whether to report the month without it or hold it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 6. Kaveri Home Goods: Amazon, November 2026, settlement and margins

- Story date: 2026-12-18 10:20
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_month 2026-11
- Purpose: service
- Prepared by: step 63: the workflow close-month ran
- Released by: step 64: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kaveri Menon,
>
> This is your Amazon month of November 2026, worked out in code from the files you sent. Every figure comes from the rows named beside it. The three things to act on come first, the detail after.
>
> Three things first
>
> 1. Money you have not received. 1 shipped order has no payment at all, though the waiting time has passed: ₹1,944.70 by your fee card. 1 more is still inside the waiting time and should bring ₹910.40 when paid.
> 2. What to raise with Amazon. Against your fee card, the payments are ₹2,381.50 short in all, ₹10 of it tax collected at source for your CA to look at, the rest in these items:
>    - Not paid: 403-1006: ₹1,944.70
>    - Fee above your fee card: 403-1008: ₹259.60
>    - Row for an order we do not have: 403-9999: ₹120
>    - Fee above your fee card: 403-1004: ₹23.60
>    - Fee above your fee card: 403-1009: ₹23.60
>    Also in the files, but not part of that figure:
>    - Return not received back on 403-1010: ₹2,360
>    - Payout not in the bank: S-5003: ₹448.80
>    - Payout short: S-5002: ₹50
> 3. What reached your bank. ₹9,487.10 of the ₹9,935.90 paid out reached your bank. ₹448.80 did not, or came short. Credits in your bank that tie to no payout: ₹1,000.
>
> The detail
>
> What Amazon should have paid, and what it paid
>
> We read 15 orders: 12 with payments, 1 shipped and not paid, 1 shipped and still inside the waiting time, 1 cancelled (cancelled orders are in none of the figures).
>
> - Going by your fee card, the orders that have had time to be paid should have brought ₹12,367.40.
> - Amazon paid ₹9,985.90.
> - That is ₹2,381.50 less than the card says. It is made up of these lines:
>   - orders not paid at all: ₹1,944.70
>   - fees above your fee card (a fee charged twice shows here), with the GST on them: ₹306.80
>   - tax collected at source above your rate: ₹10
>   - payment rows for 1 order we do not have: ₹120
>   - Not explained by any finding: ₹0
> - Left out of both totals: 1 order still inside the waiting time. By your fee card it should bring ₹910.40 when paid.
> - The payouts announced are ₹9,935.90, which is ₹50 less than the payment rows add to.
>
> Each item to raise, with the rows behind it
>
> - Not paid: 403-1006: ₹1,944.70. Ordered on 2026-11-05, 43 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹1,944.70: the sale, less the fees and the tax collected at source at your rate.
> - Fee above your fee card: 403-1008: ₹259.60. Charged above the fee card: commission ₹300 against ₹150; fixed fee ₹40 against ₹20; shipping fee ₹100 against ₹50, with the GST on the difference. The order settled ₹649.80 where the card gives ₹909.40. Rows: S-5001 Order 403-1008.
> - Row for an order we do not have: 403-9999: ₹120. Settlement rows S-5002 Adjustment 403-9999 name order 403-9999, which is not in the orders file, and net -₹120 taken from your payouts. Rows: S-5002 Adjustment 403-9999.
> - Fee above your fee card: 403-1004: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-5001 Order 403-1004.
> - Fee above your fee card: 403-1009: ₹23.60. Charged above the fee card: reverse shipping fee ₹75 against ₹55, with the GST on the difference. The order settled -₹165.20 where the card gives -₹141.60. Rows: S-5001 Order 403-1009, S-5001 Refund 403-1009.
>
> Also in the files, outside that difference
>
> - Return not received back on 403-1010: ₹2,360. The refund of ₹2,360 was taken from your payout, and the returns report shows no delivery of the goods back to you since the return was asked for on 2026-11-19. This is a loss on the goods, not a fee difference, and it is not part of the difference between the two totals. Rows: S-5002 Order 403-1010, S-5002 Refund 403-1010.
> - Payout not in the bank: S-5003: ₹448.80. Payout S-5003 of ₹448.80 for deposit on 2026-12-05 has no bank credit of that amount within ten days of that date.
> - Payout short: S-5002: ₹50. The rows of settlement S-5002 add to ₹4,417 but the payout announced is ₹4,367.
>
> For your CA to look at
>
> The tax collected at source differs from the rate your CA gave us on these orders. This is information from the files, not a claim, and we neither file nor advise on tax.
>
> - Tax collected at source differs: 403-1011: ₹10. Tax collected at source is ₹20 against ₹10 at the rate you gave. For your CA to look at; it is not a claim.
>
> Tax collected at source in the payment rows: ₹125. Tax deducted at source: ₹11.50. Your CA ties these to your returns.
>
> What each product earns
>
> - Sandalwood soy candle (KHG-CAND-01): 6 sold and paid, 0 returned, 1 shipped and still inside the waiting time (403-1016). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹6,000, fees ₹1,734.60, advertising ₹300, left after both ₹3,965.40. Product cost ₹2,400, margin ₹1,565.40, 26.09 percent of revenue. Orders: 403-1001, 403-1002, 403-1008, 403-1011, 403-1014.
> - Blue ceramic mug (KHG-MUG-02): 3 sold and paid, 1 returned. Taxable revenue after returns ₹1,500, fees ₹595.90, advertising ₹150, left after both ₹754.10. Product cost ₹660, margin ₹94.10, 6.27 percent of revenue. Orders: 403-1003, 403-1004, 403-1009, 403-1015.
> - Cotton bath towel (KHG-TOWEL-03): 2 sold and paid, 1 returned (1 not back with you), 1 shipped and not paid (403-1006). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹4,000, fees ₹997.10, advertising ₹0, left after both ₹3,002.90. No product cost on file, so no margin is shown. Orders: 403-1005, 403-1010, 403-1013.
>
> Together the products left ₹7,722.40 after fees and advertising, and the products with a cost on file earned a margin of ₹1,659.50.
>
> Margin here is before income tax. GST on sales is taken out of revenue, and GST on marketplace fees counts as a cost only if you told us you do not claim input credit on it. Tax collected and deducted at source is shown above and is not a cost.
>
> If you would like every order's own line, reply and we will send the order table as a spreadsheet. If any finding has an explanation, such as a cash order or a claim you already raised, tell us the order and we will note it. When money comes back on a finding, tell us the amount, the date and the marketplace's reference.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 7. Invoice INV/2026-27/0001 from Tallyfold Seller Desk for December 2026

- Story date: 2027-01-04 10:10
- To: kaveri@kaverihome.example
- From: con_desk
- About: ss_seller Kaveri Home Goods
- Purpose: service
- Prepared by: step 85: the workflow monthly-billing ran
- Released by: step 86: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Kaveri Menon,
>
> Invoice INV/2026-27/0001 is dated 4 January 2027, covers December 2026, and is due on 11 January 2027.
>
> - Monthly reconciliation and margin report, 14 of 31 days (18 December 2026 to 31 December 2026): ₹4,064.52
> - Share of money recovered on listed findings: 10% of ₹23.60: ₹2.36
>
> Before GST: ₹4,066.88
> GST, charged as IGST: ₹732.03
> Total to pay: ₹4,798.91
>
> The invoice itself is attached as a PDF.
>
> Please pay to Tallyfold Seller Desk, UPI tallyfold@okaxis and quote INV/2026-27/0001.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
