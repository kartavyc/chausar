# The same register comes twice, and two clients send registers with the same invoice numbers

Scenario `same-file-twice` (tests/same-file-twice.yaml), 48 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Shree Ram Sanitary: supplier invoices for November 2026 checked

- Story date: 2027-01-10 14:20
- To: kavita@shreeramsanitary.example
- From: con_desk
- About: si_month Shree Ram Sanitary 2026-11
- Purpose: service
- Prepared by: step 31: the workflow close-month ran
- Released by: step 32: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kavita Joshi,
>
> This is November 2026, checked in code from the files you sent: register-nov.csv, your purchase register (13 lines, 11 invoices), and gstr2b-nov.xlsx, the GSTR-2B (13 lines, 12 invoices). Each item names the row of your file it comes from.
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
> 4. Supplier bills unpaid for a long time. We had no payables list for November 2026, so this is not checked.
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
> - We had no payables list, so unpaid bills were not checked.
> - Credit notes, debit notes and the other sheets of the GSTR-2B are not read in this version, and pictures or PDFs of single bills are never read.
>
> If an item has an explanation, such as an invoice booked under another number, reply and tell us and we will note it. We do not file returns or give tax advice; every item here is information from your files.
>
> Regards,
> Hetal Desai
> Khata Check Services

---

## 2. Noor Electricals: supplier invoices for November 2026 checked

- Story date: 2027-01-10 14:20
- To: salim@noorelectricals.example
- From: con_desk
- About: si_month Noor Electricals 2026-11
- Purpose: service
- Prepared by: step 31: the workflow close-month ran
- Released by: step 32: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Salim Noor,
>
> This is November 2026, checked in code from the files you sent: register-nov.csv, your purchase register (13 lines, 11 invoices), and gstr2b-nov.xlsx, the GSTR-2B (13 lines, 12 invoices). Each item names the row of your file it comes from.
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
> 4. Supplier bills unpaid for a long time. We had no payables list for November 2026, so this is not checked.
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
> - We had no payables list, so unpaid bills were not checked.
> - Credit notes, debit notes and the other sheets of the GSTR-2B are not read in this version, and pictures or PDFs of single bills are never read.
>
> If an item has an explanation, such as an invoice booked under another number, reply and tell us and we will note it. We do not file returns or give tax advice; every item here is information from your files.
>
> Regards,
> Hetal Desai
> Khata Check Services
