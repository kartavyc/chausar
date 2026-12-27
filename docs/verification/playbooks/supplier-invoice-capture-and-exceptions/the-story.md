# An accountant introduces a trader, and the desk checks and reports the trader’s first month

Scenario `the-story` (tests/the-story.yaml), 59 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Supplier invoices checked against the GSTR-2B for your clients

- Story date: 2026-12-16 18:50
- To: kunal@mehta-associates.example
- From: con_desk
- About: si_firm Mehta and Associates
- Purpose: partnership
- Prepared by: step 1: the workflow find-firms ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kunal Mehta,
>
> I came across Mehta and Associates through your firm’s website, which lists GST returns and bookkeeping for hardware and building material traders. I run Khata Check Services in Surat. Each month we take a trader's purchase register and their GSTR-2B as they download them, and check every supplier invoice in code: which ones the supplier has not filed, which ones are in the GSTR-2B but were never booked, lines keyed twice, GSTINs that do not check out and bills left unpaid for a long time.
>
> The client gets one report in which every item names the row of their own file, so the list you work from before filing is already made. We do not file returns, decide on credit or give tax advice, and we never log in to the portal.
>
> If one of your clients books a lot of purchase bills and would like that list each month, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.
>
> Regards,
> Hetal Desai
> Khata Check Services
>
> This is the only note we will send you. If you would rather not hear from us at all, reply "stop".

---

## 2. Mehta and Associates suggested we write about your supplier invoices

- Story date: 2026-12-16 19:00
- To: farida@lokhandwala-hardware.example
- From: con_desk
- About: si_client Lokhandwala Hardware Mart
- Purpose: sales
- Prepared by: step 5: the scenario chose "write" at firm-replies's step agree in place of the owner (a test choice, not the owner's)
- Released by: step 6: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Farida Lokhandwala,
>
> Kunal Mehta at Mehta and Associates suggested I write to you. I run Khata Check Services in Surat, and we check the supplier invoices of businesses like Lokhandwala Hardware Mart each month.
>
> You send us your purchase register as your software exports it and the GSTR-2B for the month, and we compare them invoice by invoice. You get one report: invoices your suppliers have not filed, invoices in the GSTR-2B you have not booked, lines keyed twice or with a wrong GSTIN, and bills unpaid for a long time. Each item names the row of your file it comes from.
>
> If that would help, reply with roughly how many supplier invoices you book in a month, which software you keep your books in, and whether you or your CA can download the GSTR-2B each month. If your bills are mostly on paper and never keyed in, or you are looking for someone to file your returns, we are not the right desk.
>
> Regards,
> Hetal Desai
> Khata Check Services
>
> If you would rather not hear from us again, reply "stop" and we will not write again.

---

## 3. What we would check in your supplier invoices each month

- Story date: 2026-12-17 10:10
- To: farida@lokhandwala-hardware.example
- From: con_desk
- About: si_client Lokhandwala Hardware Mart
- Purpose: reply
- Prepared by: step 9: the scenario chose "send" at client-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Farida Lokhandwala,
>
> Thank you for telling us about Lokhandwala Hardware Mart. You book about 180 supplier invoices a month in Tally. This is what we would do.
>
> 1. Each month you send three files as you download them: your purchase register for the month, the GSTR-2B for the month, and, if you want the list of old bills, your payables list. The first time, we show you how each file's columns will be read, with your own rows beside them. After that a file whose columns have changed, that cannot be opened or that we already have is not read, and we tell you why.
> 2. Every invoice in your register is compared with the GSTR-2B by the supplier's GSTIN and the invoice number. A number written differently, such as SAT/01187 and SAT-1187, is still matched.
> 3. You get one report with the invoices your suppliers have not filed, the invoices in the GSTR-2B that you have not booked, lines keyed twice, invoices you already booked in an earlier month, GSTINs that do not check out, invoices whose figures do not add up and tax types that do not fit the two states. Each item names the row of your file.
> 4. The difference between the tax in your register and in the GSTR-2B is explained in lines that add up to it, with anything left over shown as its own line.
> 5. If you send your payables list, bills still unpaid that are past or nearing the number of days your CA gives us are listed with the date each reaches it.
>
> We do not type in bills from photos or PDFs, file returns, decide on credit, give tax advice, log in to the GST portal or write to your suppliers. Credit notes and debit notes are not checked yet.
>
> Price
>
> ₹3,500 a month, plus ₹5 for each supplier invoice in a month's register, counted once however many tax rates it carries and billed with the month in which we send that month's report.
>
> For the month you start and the month you leave, the monthly fee is charged only for the days we work for you.
>
> We cannot tell you in advance what a month will show; in a clean month the report says so. If you would like to go ahead, reply and say so.
>
> Regards,
> Hetal Desai
> Khata Check Services
>
> If you would rather not hear from us again, reply "stop".

---

## 4. Getting started: six questions and your first files

- Story date: 2026-12-17 10:20
- To: farida@lokhandwala-hardware.example
- From: con_desk
- About: si_client Lokhandwala Hardware Mart
- Purpose: reply
- Prepared by: step 11: farida@lokhandwala-hardware.example wrote back
- Released by: step 12: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Farida Lokhandwala,
>
> Thank you for going ahead. To start, please reply to this email with an answer to each of these:
>
> 1. Who should receive the monthly report?
> 2. What is your own GSTIN, all fifteen characters?
> 3. Who files your GST returns?
> 4. Would you like the list of supplier bills unpaid for a long time? If yes, we need your payables list each month as well.
> 5. Which past month would you like us to check first, for example 2026-11?
> 6. What is your business address, as it should appear on our invoices to you?
>
> For that month, please also send these files as you download them, without changing them:
>
> - your purchase register for the month, from the software you keep your books in,
> - the GSTR-2B for the month, the Excel file from the GST portal,
> - your list of unpaid supplier bills, if you answered yes to question 4.
>
> We never ask for your login or your password, for the portal or for your books. You download the files yourself.
>
> Regards,
> Hetal Desai
> Khata Check Services

---

## 5. Lokhandwala Hardware Mart: supplier invoices for November 2026 checked

- Story date: 2026-12-18 13:10
- To: farida@lokhandwala-hardware.example
- From: con_desk
- About: si_month Lokhandwala Hardware Mart 2026-11
- Purpose: service
- Prepared by: step 40: the workflow close-month ran
- Released by: step 41: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Farida Lokhandwala,
>
> This is November 2026, checked in code from the files you sent: purchase-register-nov.csv, your purchase register (13 lines, 11 invoices), and gstr2b-nov.xlsx, the GSTR-2B (13 lines, 12 invoices), with your payables list bills-payable.csv. Each item names the row of your file it comes from.
>
> What to do first
>
> 1. Invoices your suppliers have not filed. 1 invoice in your register is not in the GSTR-2B, with ₹900 of tax. Ask these suppliers to file them; your CA decides what it means for your credit.
>    - Patel Packaging Works (24AAJFP8890L1ZH), invoice PP/552 of 12 November 2026: tax ₹900, not in the GSTR-2B. Register row 12.
>
> 2. Invoices you have not booked. 2 invoices in the GSTR-2B are not in your register, with ₹2,520 of tax. Find the bill and book it, or tell your CA if it is not yours.
>    - Anand Hardware Distributors (24AAKFA5592G1ZD), invoice AH/2026/77 of 25 November 2026: tax ₹1,620, in the GSTR-2B (filed by the supplier on 11 December 2026) and not in your register. GSTR-2B row 19.
>    - Deccan Paints and Coatings (29AACCD7302P1ZB), invoice DP-4412 of 27 November 2026: tax ₹900, in the GSTR-2B (filed by the supplier on 9 December 2026) and not in your register. GSTR-2B row 20.
>
> 3. Corrections in your books. 5 items:
>    - Bharat Fasteners (27AAHCB5521M1ZH), invoice BF/2611 of 6 November 2026: keyed twice, the same in every figure, so its tax of ₹4,500 is counted twice. Register rows 7 and 8.
>    - Sahyadri Tools (27AAMFS4149N1ZN), invoice ST/3390 of 14 November 2026: the GSTIN 27AAMFS4149N1ZN does not have the form of a GSTIN, or its last character does not follow from the first fourteen, so it may be keyed wrongly. Register row 13.
>    - Malabar Plywood Mills (32AABCM4470R1Z5), invoice MP/9012 of 15 November 2026: taxable value ₹20,000 and tax ₹3,600 make ₹23,600, but the invoice value is ₹23,700. Register row 14.
>    - Sahyadri Tools (27AAMFS1149N1ZN), invoice ST/3401 of 22 November 2026: at 12% on ₹5,000 the tax would be ₹600, and the register has ₹700. Register row 18.
>    - Sahyadri Tools (27AAMFS4149N1ZN), invoice ST/3390 of 14 November 2026: your register has GSTIN 27AAMFS4149N1ZN and the GSTR-2B has 27AAMFS1149N1ZN (Sahyadri Tools) for the same invoice number and taxable value. Register row 13, GSTR-2B row 13.
>
> 4. Supplier bills unpaid for a long time. 2 bills, with ₹22,420 pending, are past the 180 days from their date that your CA gave us, or 30 days or less from reaching it:
>    - Patel Packaging Works, bill PP/388 of 12 June 2026: ₹14,160 pending; it passed 180 days on 9 December 2026. Payables row 6.
>    - Kohinoor Electricals, bill KE/612 of 5 July 2026: ₹8,260 pending; it reaches 180 days on 1 January 2027. Payables row 7.
>
> How the tax in your register and in the GSTR-2B differ
>
> - Your register has ₹24,700.40 of tax.
> - The GSTR-2B has ₹21,660 of tax.
> - Your register has ₹3,040.40 more tax than the GSTR-2B. It is made up of:
>   - Invoices not in the GSTR-2B: ₹900 more in your register
>   - Lines keyed twice: ₹4,500 more in your register
>   - Invoices booked in an earlier month and not in this GSTR-2B: ₹0
>   - Invoices in both whose tax differs, listed below: ₹160 more in your register
>   - Differences within ₹1 on an invoice, treated as rounding: ₹0.40 more in your register
>   - GSTR-2B invoices not in your register: ₹2,520 more in the GSTR-2B
>   - Not explained by any item: ₹0
>
> Invoices in both whose figures differ
>
> Ask the supplier which figure is right, or correct your books.
> - Kohinoor Electricals (27ABBPK6611E1Z1), invoice KE/778 of 10 November 2026: tax ₹2,160 in your register and ₹2,000 in the GSTR-2B, ₹160 more in your register. Register row 11, GSTR-2B row 12.
>
> Matched although the invoice number is written differently
>
> - Shree Ambica Traders (24AAQFS2231D1ZH): SAT/01187 in your register and SAT-1187 in the GSTR-2B, register row 6, GSTR-2B row 8.
> - Shree Ambica Traders (24AAQFS2231D1ZH): SAT/01150 in your register and SAT/1150 in the GSTR-2B, register row 16, GSTR-2B row 16.
>
> For your CA to look at
>
> This is what the files say, not advice. Your CA decides what each one means.
> - Nashik Steel Works (27AAEFN3381C1ZH), invoice NSW/115 of 18 November 2026: the supplier is in your state and the invoice carries IGST of ₹2,700. Register row 15.
> - Shree Ambica Traders (24AAQFS2231D1ZH), invoice SAT/01150 of 28 October 2026: dated outside November 2026 and booked in this month’s register. Register row 16.
> - Deccan Paints and Coatings (29AACCD7302P1ZB), invoice DP-4412 of 27 November 2026: the GSTR-2B marks credit on this invoice as not available. GSTR-2B row 20.
>
> What we could not check
>
> - Credit notes, debit notes and the other sheets of the GSTR-2B are not read in this version, and pictures or PDFs of single bills are never read.
>
> If an item has an explanation, such as an invoice booked under another number, reply and tell us and we will note it. We do not file returns or give tax advice; every item here is information from your files.
>
> Regards,
> Hetal Desai
> Khata Check Services

---

## 6. Invoice INV/2026-27/0001 from Khata Check Services for December 2026

- Story date: 2027-01-03 10:10
- To: farida@lokhandwala-hardware.example
- From: con_desk
- About: si_client Lokhandwala Hardware Mart
- Purpose: service
- Prepared by: step 56: the workflow monthly-billing ran
- Released by: step 57: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Farida Lokhandwala,
>
> Our invoice INV/2026-27/0001 for December 2026 is attached as a PDF. It is dated 3 January 2027 and payable by 10 January 2027.
>
> What it charges:
> - ₹1,580.65 for Monthly supplier invoice check, 14 of 31 days (18 December 2026 to 31 December 2026)
> - ₹55 for Supplier invoices checked (invoice in a register reported that month)
>
> ₹1,635.65 in all, with no GST added.
>
> The supplier invoices charged for are counted in code from your own registers, in the months whose report we sent you in December 2026:
>
> - November 2026: 11 invoices in your register, report of 18 December 2026
>
> An invoice with several tax rates counts once. If a count looks wrong to you, say so and we will count again from your register.
>
> Payment details: Khata Check Services, UPI khatacheck@okhdfcbank. Please mention INV/2026-27/0001 with the payment.
>
> Regards,
> Hetal Desai
> Khata Check Services
