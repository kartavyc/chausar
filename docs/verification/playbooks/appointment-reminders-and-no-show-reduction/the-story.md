# From the first note to a practice to its first invoice

Scenario `the-story` (tests/the-story.yaml), 46 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Fewer empty slots at Smile Studio Dental

- Story date: 2026-12-16 15:40
- To: anita@smilestudio.example
- From: con_desk
- About: ar_practice Smile Studio Dental
- Purpose: outreach
- Prepared by: step 1: the workflow find-practices ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Pillai,
>
> I found Smile Studio Dental on its public listing. I run Slotkeep, a small desk in Kochi that reminds a practice's booked clients two hours before their appointment, from the practice's own WhatsApp number.
>
> We read the answers, tell you the same day who has cancelled so you can offer the slot to someone else, and each week show you how many clients did not come, next to your rate before we started. You approve every reminder before it goes.
>
> If empty slots cost you money, reply and tell me roughly how many appointments you take in a week. I will write once more only if you answer.
>
> Regards,
> Ravi Menon
> Slotkeep
>
> If you would rather not hear from us at all, reply "stop".

---

## 2. How we would remind your clients

- Story date: 2026-12-16 15:50
- To: anita@smilestudio.example
- From: con_desk
- About: ar_practice Smile Studio Dental
- Purpose: service
- Prepared by: step 5: the scenario chose "send" at practice-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 6: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Pillai,
>
> Thank you for telling us about Smile Studio Dental. You take about 70 appointments a week, and you think about 15 percent of clients do not come. Here is what we would do.
>
> 1. You send us your diary of the last eight weeks, so we can measure your no-show rate before we start, and your upcoming bookings with each client's phone number and whether they agreed to reminders.
> 2. Two hours before each appointment, the client gets a short reminder from your own WhatsApp number with the day and the time, and nothing about their treatment. You approve each one before it goes. If you move or cancel the appointment on your diary after that, the reminder does not go. WhatsApp lets a business start a conversation only with wording it has approved, so we send you the reminder's wording and you submit it once from your WhatsApp Business account before we start.
> 3. We read the answers. A confirmation is noted on your diary; a cancellation comes to you the same day so you can offer the slot to someone else.
> 4. Each week you get one page: appointments held, cancelled and missed, and your no-show rate next to the rate before we started.
>
> We never write to anyone who did not book with you, never send offers, and never book or move appointments ourselves.
>
> Price
>
> ₹2,500 a month.
>
> For the month you start and the month you leave, the fee is charged only for the days we work for you.
>
> If you would like to go ahead, reply and say so.
>
> Regards,
> Ravi Menon
> Slotkeep

---

## 3. (no subject)

- Story date: 2026-12-17 08:45
- To: +919800000001 by whatsapp, approved template appointment_reminder
- From: con_smile, which belongs to Smile Studio Dental
- About: ar_appointment Arjun Menon
- Purpose: service
- Prepared by: step 14: the workflow reminder-run ran
- Released by: step 17: the scenario approved every waiting text in place of the owner (a test approval, not the owner's); it left at its set time, at step 24: the clock moved on to 08:45

> Hello Arjun Menon, this is Smile Studio Dental. A reminder of your appointment on 17 December 2026 at 10:30.
>
> Reply YES to confirm, or CANCEL if you cannot come so we can offer the time to someone else. Reply STOP to receive no more reminders.

---

## 4. (no subject)

- Story date: 2026-12-17 12:15
- To: +919800000002 by whatsapp, approved template appointment_reminder
- From: con_smile, which belongs to Smile Studio Dental
- About: ar_appointment Lakshmi Iyer
- Purpose: service
- Prepared by: step 22: the workflow reminder-run ran
- Released by: step 23: the scenario approved every waiting text in place of the owner (a test approval, not the owner's); it left at its set time, at step 29: the clock moved on to 12:15

> Hello Lakshmi Iyer, this is Smile Studio Dental. A reminder of your appointment on 17 December 2026 at 14:00.
>
> Reply YES to confirm, or CANCEL if you cannot come so we can offer the time to someone else. Reply STOP to receive no more reminders.

---

## 5. Lakshmi Iyer cancelled 17 December 2026 at 14:00

- Story date: 2026-12-17 12:25
- To: anita@smilestudio.example
- From: con_desk
- About: ar_practice Smile Studio Dental
- Purpose: service
- Prepared by: step 31: +919800000002 wrote back
- Released by: step 32: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Pillai,
>
> Lakshmi Iyer answered our reminder and cannot come on 17 December 2026 at 14:00. We have marked it cancelled on our copy of your diary. The time is free to offer to someone else.
>
> Regards,
> Ravi Menon
> Slotkeep

---

## 6. Your appointments: report to 17 December 2026

- Story date: 2026-12-18 12:25
- To: anita@smilestudio.example
- From: con_desk
- About: ar_practice Smile Studio Dental
- Purpose: service
- Prepared by: step 42: the workflow weekly-report ran
- Released by: step 43: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Pillai,
>
> This first report covers appointments we tracked from the start of your reminder service through 17 December 2026.
>
> - Appointments that took place: 2
> - Cancelled in advance: 2
> - Missed without notice: 0
>
> Your no-show rate in this time was 0 percent. Before we started you estimated it at 15 percent.
>
> If an appointment is shown wrongly, tell us and we will correct it.
>
> Regards,
> Ravi Menon
> Slotkeep

---

## 7. Slotkeep: invoice INV/2026-27/0001, reminders in December 2026

- Story date: 2027-01-02 10:10
- To: anita@smilestudio.example
- From: con_desk
- About: ar_practice Smile Studio Dental
- Purpose: service
- Prepared by: step 45: the workflow monthly-billing ran
- Released by: step 46: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Anita Pillai,
>
> Here is invoice INV/2026-27/0001 for reminding your clients in December 2026, dated 2 January 2027. It is due on 9 January 2027.
>
> What it covers:
> - ₹1,290.32 for Monthly reminders, 16 of 31 days (16 December 2026 to 31 December 2026)
>
> There is no GST on this invoice.
> To pay: ₹1,290.32
>
> You will find the invoice attached as a PDF.
>
> You can pay to Slotkeep, UPI slotkeep@okicici. Please write INV/2026-27/0001 as the reference.
>
> With thanks,
> Ravi Menon
> Slotkeep
