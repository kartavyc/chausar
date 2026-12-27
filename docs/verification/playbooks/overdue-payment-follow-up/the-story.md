# A month of the desk, from the first accountant to the end of an engagement

Scenario `the-story` (tests/the-story.yaml), 86 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Overdue invoices among your clients in Pune

- Story date: 2026-12-16 15:40
- To: anand@kulkarni-ca.example
- From: con_desk
- About: od_accountant Kulkarni and Associates
- Purpose: partnership
- Prepared by: step 1: the workflow find-accountants ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anand Kulkarni,
>
> I found Kulkarni and Associates through your firm's website, which lists bookkeeping and GST returns for manufacturers in Bhosari. I run Ledgerline Services, a small desk in Pune that follows up overdue invoices owed to small manufacturers and service firms by their business customers.
>
> Your clients may know the pattern: invoices age month after month because nobody has time to write the reminders, record the part payments and keep track of what each customer said. We do that from the client's own mailbox, in their name, and the client approves every reminder before it goes. Each week they get one page showing what is still owed, what was paid and what was promised.
>
> If one of your clients would find that useful, you are welcome to introduce us, and I will write to them once. We neither pay nor ask for referral fees.
>
> Regards,
> Priya Nair
> Ledgerline Services
>
> This is the only note we will send you. If you would rather not hear from us at all, reply "stop".

---

## 2. Kulkarni and Associates suggested we write about overdue invoices

- Story date: 2026-12-16 15:50
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: sales
- Prepared by: step 4: the scenario chose "write" at accountant-replies's step agree in place of the owner (a test choice, not the owner's)
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> Anand Kulkarni at Kulkarni and Associates suggested I write to you. I run Ledgerline Services, a small desk in Pune that follows up overdue invoices for businesses like Meera Textiles.
>
> If some of your customers are paying late, we can take the follow-up off your hands. Reminders go from your own mailbox, in your name, and you approve every one before it is sent. We read the replies, record promises and payments, and send you one page each week.
>
> If that would help, reply with roughly how many invoices are overdue, how late the oldest one is, and whether any of them are disputed. Your customers should be businesses rather than individuals; we do not follow up individuals.
>
> Regards,
> Priya Nair
> Ledgerline Services
>
> If you would rather not hear from us again, reply "stop" and we will not write again.

---

## 3. How we would follow up your overdue invoices

- Story date: 2026-12-17 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: reply
- Prepared by: step 8: the scenario chose "send" at client-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 9: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> Thank you for telling us about your invoices. You have 9 overdue, the oldest 75 days past due, and you think about 10 percent of the money is disputed. Here is what we would do.
>
> 1. You send us your list of unpaid invoices. We import it, set aside duplicates, invoices to individuals and any without delivery proof, and send the list back so you can tell us whose contacts we may write to.
> 2. Each confirmed invoice gets up to four reminders, from friendly to a last note, a week or more apart. Each one quotes what is still owed that day and leaves from your own mailbox, signed by the person you choose. You approve each one before it goes.
> 3. We read every reply the day it arrives. A promised date is recorded and reminders wait until it passes. A dispute stops the reminders and comes to you the same day.
> 4. You tell us about payments as they arrive. A part payment gets its own thank-you, and later reminders quote what is left.
> 5. Each week you get one page: what is still owed, what was paid and what was promised.
>
> We do not send legal notices, phone your customers or write to anyone you have not confirmed.
>
> Price
>
> ₹4,000 a month, plus 5 percent of the money your customers pay on an invoice after our first reminder about it was sent. Money paid before then, and anything already paid when your list reaches us, is never counted. Each of our invoices lists the payments the share was worked out from.
>
> For the month you start and the month you leave, the monthly fee is charged only for the days we work for you. If you start on the 18th of a 31-day month, for example, you pay for 14 of its 31 days.
>
> We cannot tell you in advance how much will be paid; the weekly page shows it as it happens. If you would like to go ahead, reply and say so.
>
> Regards,
> Priya Nair
> Ledgerline Services
>
> If you would rather not hear from us again, reply "stop".

---

## 4. Getting started: five questions and your invoice list

- Story date: 2026-12-17 10:20
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: reply
- Prepared by: step 10: meera@meeratextiles.example wrote back
- Released by: step 11: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> Thank you for going ahead. To begin, please answer each of these in a reply to this email:
>
> 1. Who should we speak to about invoices?
> 2. Is your business registered on Udyam as a micro or small enterprise?
> 3. How should reminders sound, warm, neutral or formal?
> 4. Whose name should sign the reminders?
> 5. Who at your customers may we write to, and who should we never contact?
>
> Please also send your list of unpaid invoices as a spreadsheet, with for each invoice: the number, the customer, the contact's email, whether the customer is a business, the invoice date, the due date, the amount, anything already paid, and whether you hold delivery proof. An export from Tally or Zoho Books is fine.
>
> Once we have your list we will send it back for you to confirm, and then arrange a short call to connect your mailbox. We never ask for your password.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 5. Your invoice list as we have it: please confirm

- Story date: 2026-12-18 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 15: the workflow invoice-intake ran
- Released by: step 16: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> We have imported your list. Here is each invoice as we hold it:
>
> - MT-1044, Om Sai Fabricators: ₹52,000 still owed, due 30 October 2026. Contact: Prakash More, prakash@omsaifab.example.
> - MT-1043, Vardhan Packaging: ₹35,000 still owed, due 5 November 2026. Contact: Ajay Shah, ajay@vardhanpack.example.
> - MT-1041, Sharada Auto Components: ₹48,000 still owed, due 9 November 2026. Contact: Rohan Patil, rohan@sharada-auto.example.
> - MT-1045, Deepa Kulkarni: ₹9,500 still owed, due 17 November 2026. Contact: Deepa Kulkarni, deepa.k@example.invalid. The customer is an individual, so we will not remind.
> - MT-1042, Kiran Engineering Works: ₹40,000 still owed, due 19 November 2026. Contact: Sunita Rao, accounts@kiranengg.example.
> - MT-1046, Shree Logistics: ₹27,000 still owed, due 1 December 2026. Contact: Manoj Pawar, manoj@shreelogistics.example. No delivery proof on file, so we will not remind until you have it.
>
> MT-1042 appears more than once in your list. We have kept it once.
>
> Please reply with the invoice numbers whose contacts we may write to. We will write to no one else.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 6. Invoice MT-1042 from Meera Textiles

- Story date: 2026-12-18 10:20
- To: accounts@kiranengg.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1042
- Purpose: payment_reminder
- Prepared by: step 26: the workflow reminder-run ran
- Released by: step 27: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunita Rao,
>
> A gentle note from Meera Textiles that invoice MT-1042, dated 20 October 2026, was due for payment on 19 November 2026. The amount still owed is ₹40,000, after the payments already received.
>
> If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 7. Invoice MT-1043 from Meera Textiles

- Story date: 2026-12-18 10:20
- To: ajay@vardhanpack.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1043
- Purpose: payment_reminder
- Prepared by: step 26: the workflow reminder-run ran
- Released by: step 27: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Ajay Shah,
>
> A gentle note from Meera Textiles that invoice MT-1043, dated 6 October 2026, was due for payment on 5 November 2026. The amount still owed is ₹35,000.
>
> If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 8. Invoice MT-1044 from Meera Textiles

- Story date: 2026-12-18 10:20
- To: prakash@omsaifab.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1044
- Purpose: payment_reminder
- Prepared by: step 26: the workflow reminder-run ran
- Released by: step 27: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Prakash More,
>
> A gentle note from Meera Textiles that invoice MT-1044, dated 30 September 2026, was due for payment on 30 October 2026. The amount still owed is ₹52,000.
>
> If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 9. Invoice MT-1041 from Meera Textiles

- Story date: 2026-12-18 10:20
- To: rohan@sharada-auto.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1041
- Purpose: payment_reminder
- Prepared by: step 26: the workflow reminder-run ran
- Released by: step 27: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rohan Patil,
>
> A gentle note from Meera Textiles that invoice MT-1041, dated 10 October 2026, was due for payment on 9 November 2026. The amount still owed is ₹48,000.
>
> If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 10. Sharada Auto Components disputes invoice MT-1041

- Story date: 2026-12-21 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 37: rohan@sharada-auto.example wrote back
- Released by: step 38: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> Sharada Auto Components has replied about invoice MT-1041 (₹48,000, due 9 November 2026) and disputes it. In short, as we read it: Ten of the forty cartons arrived damaged, and they reported it to your driver on delivery.
>
> Their reply is in your mailbox, in the thread about this invoice, in their own words.
>
> We have stopped reminders on this invoice. Once you have spoken to them, please tell us whether it is settled and reminders should go on, or whether you would rather leave it.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 11. Your overdue invoices: report to 21 December 2026

- Story date: 2026-12-22 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 40: the workflow weekly-report ran
- Released by: step 41: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> This is your first report. It covers everything we have recorded since you started with us, up to 21 December 2026.
>
> Payments recorded: ₹15,000 in 1 payment, of which ₹15,000 came after one of our reminders.
>
> - ₹15,000 from Kiran Engineering Works for MT-1042, paid on 21 December 2026.
>
> Still owed: ₹1,96,500 on 6 invoices.
>
> - MT-1044, Om Sai Fabricators: ₹52,000, 52 days past due. Reminders running, 1 sent.
> - MT-1043, Vardhan Packaging: ₹35,000, 46 days past due. Promised for 28 December 2026.
> - MT-1041, Sharada Auto Components: ₹48,000, 42 days past due. Disputed; waiting for your decision.
> - MT-1045, Deepa Kulkarni: ₹9,500, 34 days past due. Not reminded: the customer is an individual.
> - MT-1042, Kiran Engineering Works: ₹25,000, 32 days past due. Reminders running, 1 sent.
> - MT-1046, Shree Logistics: ₹27,000, 20 days past due. Not reminded: no delivery proof on file.
>
> If a customer has paid you and it is not shown here, please tell us the date, amount and reference, and we will record it before the next reminder.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 12. Thank you: payment towards invoice MT-1042

- Story date: 2026-12-23 10:10
- To: accounts@kiranengg.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1042
- Purpose: payment_reminder
- Prepared by: step 43: the workflow reminder-run ran
- Released by: step 44: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunita Rao,
>
> Thank you for your payment towards invoice MT-1042 from Meera Textiles. With it, ₹35,000 of ₹60,000 has been paid, and ₹25,000 is still owed.
>
> If the rest is on its way, a reply with the date you expect to pay it would help us keep our records right.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 13. Payment date for invoice MT-1044

- Story date: 2026-12-26 10:10
- To: prakash@omsaifab.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1044
- Purpose: payment_reminder
- Prepared by: step 47: the workflow reminder-run ran
- Released by: step 48: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Prakash More,
>
> We wrote on 18 December 2026 about invoice MT-1044 from Meera Textiles, which was due on 30 October 2026. ₹52,000 is still owed on it.
>
> Could you let us know the date you plan to pay? If something about the invoice or the work needs to be put right first, please tell us what it is so it can be sorted out.
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 14. Your overdue invoices: report to 29 December 2026

- Story date: 2026-12-29 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 50: the workflow weekly-report ran
- Released by: step 51: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> This report covers everything we recorded from your last report on 21 December 2026 up to 29 December 2026, whatever day the money arrived.
>
> No payments were recorded in that time.
>
> Still owed: ₹1,96,500 on 6 invoices.
>
> - MT-1044, Om Sai Fabricators: ₹52,000, 60 days past due. Reminders running, 2 sent.
> - MT-1043, Vardhan Packaging: ₹35,000, 54 days past due. Promised for 28 December 2026.
> - MT-1041, Sharada Auto Components: ₹48,000, 50 days past due. Disputed; waiting for your decision.
> - MT-1045, Deepa Kulkarni: ₹9,500, 42 days past due. Not reminded: the customer is an individual.
> - MT-1042, Kiran Engineering Works: ₹25,000, 40 days past due. Promised for 30 December 2026.
> - MT-1046, Shree Logistics: ₹27,000, 28 days past due. Not reminded: no delivery proof on file.
>
> If a customer has paid you and it is not shown here, please tell us the date, amount and reference, and we will record it before the next reminder.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 15. Invoice MT-1042: a new payment date

- Story date: 2027-01-01 10:10
- To: accounts@kiranengg.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1042
- Purpose: payment_reminder
- Prepared by: step 54: the workflow reminder-run ran
- Released by: step 55: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunita Rao,
>
> Thank you for letting us know that invoice MT-1042 from Meera Textiles would be paid by 30 December 2026. The payment has not reached us yet, and ₹25,000 is still owed.
>
> If it has been paid, please reply with the payment reference so we can match it. If the date has moved, could you tell us the new one?
>
> Regards,
> Meera Joshi, Accounts
> Meera Textiles

---

## 16. Invoice INV/2026-27/0001 from Ledgerline Services for December 2026

- Story date: 2027-01-02 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 59: the workflow monthly-billing ran
- Released by: step 61: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Meera Joshi,
>
> Here is invoice INV/2026-27/0001, dated 2 January 2027, for December 2026. It is due on 9 January 2027.
>
> - Monthly follow-up, 14 of 31 days (18 December 2026 to 31 December 2026), ₹1,806.45
> - Share of money paid after our first reminder: 5% of ₹50,000, ₹2,500
>
> Amount: ₹4,306.45
> No GST is added to this invoice.
> Total to pay: ₹4,306.45
>
> The share is worked out from ₹50,000 your customers paid in the month on invoices after our first reminder about them was sent:
>
> - 21 December 2026: ₹15,000, reference UTR KKBK0000123
> - 28 December 2026: ₹35,000, reference UTR HDFC0000456
>
> Payments made before our first reminder, and anything already paid when your list reached us, are not counted. If any of these should not be, please tell us and we will correct the invoice.
>
> The invoice itself is attached to this email as a PDF.
>
> Please pay to: Ledgerline Services, UPI ledgerline@okaxis, quoting INV/2026-27/0001.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 17. Invoice MT-1044: ₹52,000 outstanding

- Story date: 2027-01-06 10:10
- To: prakash@omsaifab.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1044
- Purpose: payment_reminder
- Prepared by: step 66: the workflow reminder-run ran
- Released by: step 67: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Dear Prakash More,
>
> Invoice MT-1044 from Meera Textiles fell due on 30 October 2026 and is now 68 days past that date. ₹52,000 remains outstanding. Meera Textiles is registered as a micro or small enterprise, and the payment period agreed for this invoice has passed.
>
> Please arrange payment, or let us know by return when it will be made, and send the payment reference so we can match it. If anything about the invoice is in question, please tell us now.
>
> Yours sincerely,
> Meera Joshi, Accounts
> Meera Textiles

---

## 18. Your overdue invoices: report to 6 January 2027

- Story date: 2027-01-06 10:20
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 68: the workflow weekly-report ran
- Released by: step 69: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> This report covers everything we recorded from your last report on 29 December 2026 up to 6 January 2027, whatever day the money arrived.
>
> Payments recorded: ₹60,000 in 2 payments, of which ₹60,000 came after one of our reminders.
>
> - ₹35,000 from Vardhan Packaging for MT-1043, paid on 28 December 2026.
> - ₹25,000 from Kiran Engineering Works for MT-1042, paid on 5 January 2027.
>
> Still owed: ₹1,36,500 on 4 invoices.
>
> - MT-1044, Om Sai Fabricators: ₹52,000, 68 days past due. Reminders running, 3 sent.
> - MT-1041, Sharada Auto Components: ₹48,000, 58 days past due. Disputed; waiting for your decision.
> - MT-1045, Deepa Kulkarni: ₹9,500, 50 days past due. Not reminded: the customer is an individual.
> - MT-1046, Shree Logistics: ₹27,000, 36 days past due. Not reminded: no delivery proof on file.
>
> If a customer has paid you and it is not shown here, please tell us the date, amount and reference, and we will record it before the next reminder.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 19. Invoice MT-1044: our last reminder

- Story date: 2027-01-16 10:10
- To: prakash@omsaifab.example
- From: con_meera, which belongs to Meera Textiles
- About: od_invoice MT-1044
- Purpose: payment_reminder
- Prepared by: step 71: the workflow reminder-run ran
- Released by: step 72: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Dear Prakash More,
>
> This is our last reminder about invoice MT-1044 from Meera Textiles, due on 30 October 2026. ₹52,000 is still owed. We have written 3 times before, most recently on 6 January 2027.
>
> We will send no more reminders. Any further step about this invoice will come from Meera Textiles itself. If anything about this invoice is in question, or the payment has already been made, please reply with the details so the records can be put right.
>
> Yours sincerely,
> Meera Joshi, Accounts
> Meera Textiles

---

## 20. Invoice MT-1044: all reminders sent

- Story date: 2027-01-26 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 74: the workflow reminder-run ran
- Released by: step 75: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> Invoice MT-1044 to Om Sai Fabricators has had all 4 of its reminders, the last on 16 January 2027. ₹52,000 is still owed, and we will send nothing more about it.
>
> Would you like to take it further with your adviser, or leave it? If you want to take it further, we will send you a summary of the invoice, every reminder and every payment for them.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 21. Invoice MT-1044: summary for your adviser

- Story date: 2027-01-27 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 76: the workflow decide-invoice ran
- Released by: step 77: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> As you asked, here is what we hold about invoice MT-1044.
>
> - Customer: Om Sai Fabricators
> - Invoice date: 30 September 2026
> - Due date: 30 October 2026
> - Amount: ₹52,000
> - Purchase order or contract: PO-741
> - Delivery proof on file: yes
> - Reminders sent: 4, the first on 18 December 2026 and the last on 16 January 2027
> - Still owed: ₹52,000
>
> Payments recorded:
> - None.
>
> The full text of every reminder and reply is in your mailbox, in the thread with Om Sai Fabricators.
>
> As a registered micro or small enterprise, you may be able to refer a delayed payment to the Micro and Small Enterprises Facilitation Council under the MSMED Act, 2006, through the government's MSME Samadhaan portal, samadhaan.msme.gov.in. Your adviser can tell you whether that suits this invoice and how to apply.
>
> We will send no more reminders about this invoice.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 22. Your follow-up has ended

- Story date: 2027-01-29 10:10
- To: meera@meeratextiles.example
- From: con_desk
- About: od_client Meera Textiles
- Purpose: service
- Prepared by: step 79: the workflow end-engagement ran
- Released by: step 80: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meera Joshi,
>
> As agreed, we have stopped the follow-up for Meera Textiles. No more reminders will be sent, and every invoice still open has been closed on our side.
>
> What we have removed:
>
> - The names and email addresses of your customers' contacts on 7 invoices, with 7 earlier versions of them, and the list of contacts you allowed us to write to.
> - The 9 reminders we sent to your customers about those invoices: who they went to, every subject and text, and every reply with what we read from it.
> - 2 of our own letters to you about those invoices, and any replies to them, because they named your customers' contacts.
> - Our inbox's own copy of those 11 conversations, 14 messages in all, counting replies.
>
> What we still hold, and why:
>
> - Your own details: your name and email address, what you agreed with us and the answers you gave, and our other letters, weekly reports and invoices to you. Our invoices to you stay in our accounts for 8 years. Nothing removes the rest by itself; if you would like it removed, reply to this letter.
> - The invoice numbers, amounts, dates and your customers' business names, with the payments recorded against them. Our invoices to you were worked out from them, so we keep them with our accounts for 8 years.
> - For each set of reminders, its dates, how many were sent and how it ended, with nothing that says who they went to. Our figures and sending limits go by these.
> - Anyone who asked us not to write to them stays on our do-not-contact list, because the same person may also owe someone else we work for.
> - Backups of our workspace made before today still hold what was removed until they are replaced. We keep the last seven daily backups, and each new one replaces the oldest, so on a day our computer is off nothing is replaced.
>
> Your mailbox: we are disconnecting it from our workspace. You can also withdraw our access yourself at any time. For a Google account, open myaccount.google.com/linkedapps, choose "Access to your Google Account", then us, then "See details" and "Remove access", and confirm. For a Microsoft or work mailbox, remove us from the apps that can use your account, or ask whoever manages your email. The reminders we sent and the replies to them stay in your mailbox; they are yours.
>
> Thank you for working with us.
>
> Regards,
> Priya Nair
> Ledgerline Services
