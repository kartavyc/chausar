# An accountant introduces a client, and the desk keeps the client's dates for a month

Scenario `the-story` (tests/1-the-story.yaml), 95 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Dates your small-business clients can miss

- Story date: 2026-12-16 15:40
- To: anand@joshikulkarni.example
- From: con_desk
- About: rc_referrer Joshi and Kulkarni Associates
- Purpose: partnership
- Prepared by: step 1: the workflow find-referrers ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anand Joshi,
>
> I found Joshi and Kulkarni Associates through your firm's own website, which says you look after small manufacturers in Pune. I run Duedate Desk, a small desk in Pune that keeps a register of the licences, renewals and filing dates of a small business, reads each date on the authority's own page, and reminds the owner as it comes near, with the document to get ready.
>
> You file what clients ask you to file, and still a licence ends or a form slips past, and it reaches you as an emergency. Our reminders go to the owner, and a date that has passed with nothing on file goes to you as well, if the client allows it. We do not file returns, give tax or legal advice, or hold anyone's login.
>
> If a client of yours could use that, introduce us and I will write to them once, nothing more. No referral fee is paid or asked for either way.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
>
> You will not get a second note from us. If you would prefer to hear nothing at all, reply "stop".

---

## 2. Joshi and Kulkarni Associates suggested we write about your renewal dates

- Story date: 2026-12-16 15:50
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_client Sunrise Packaging Works
- Purpose: sales
- Prepared by: step 4: the scenario chose "write" at referrer-replies's step agree in place of the owner (a test choice, not the owner's)
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Anand Joshi at Joshi and Kulkarni Associates suggested I write to you. I run Duedate Desk, a small desk in Pune that keeps the renewal and filing dates of small businesses like Sunrise Packaging Works.
>
> You send us a list of what you hold: your registrations, licences and filings, with the date printed on each certificate. We read each date on the authority's own page, send you back a register to read against your certificates, and then remind you as each date comes within thirty, fourteen, seven and one day, saying what to get ready, never more than one message a day. You send us the acknowledgement when it is done and we keep it. On the first of each month you get everything in one letter.
>
> If that would help, reply with what kind of business you run, how many people work in it, which registrations you hold, and whether you have the certificates and the last acknowledgements at hand. We do not file, we never ask for a login, and we cannot say what a penalty would be; your accountant does that.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
>
> If you would rather not hear from us again, reply "stop" and we will not write again.

---

## 3. What we would do with your renewal and filing dates

- Story date: 2026-12-17 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_client Sunrise Packaging Works
- Purpose: reply
- Prepared by: step 8: the scenario chose "send" at client-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 9: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Thank you for telling us about Sunrise Packaging Works. Here is what we would do.
>
> 1. You send us your list of registrations, licences and filings as a spreadsheet, one line for each, with the date printed on the certificate or the last acknowledgement. A sheet we cannot read in full is refused whole, with the row and the reason, and nothing from it is kept.
> 2. We read each date on the official page of the authority and record the page and the day we read it. A line we have not read stays marked "not yet checked", and we send no reminder on it as if the date were certain.
> 3. We send you the register, and the calendar starts when you have read it against your certificates and said it is right.
> 4. We remind you as each date comes within thirty, fourteen, seven and one day, naming the item, the authority, the date and the documents to get ready. A reminder goes only for a date we read on the authority's page in the last 90 days. We write to you once a day at most, so when several dates need a reminder on the same day, the later ones reach you on the days after.
> 5. When an item is done you send us the acknowledgement number and the day, and we keep them. A repeating item then gets its next date, which we read again before it is reminded.
> 6. If a date passes and nothing has reached us, we tell you once, and your accountant too if you have allowed it.
> 7. On the first of each month you get one letter with the next ninety days, what has passed, and what is not yet checked.
>
> We do not file, sign in to a portal, hold a password or give tax or legal advice, and we cannot say that a date will be met or a penalty avoided. We remind; you and your accountant act.
>
> Price
>
> ₹2,500 a month. GST of 18 percent is added to it. For the month you start and the month you leave, the fee is charged only for the days we work for you.
>
> The first register is built from your list without charge, so you can read it against your certificates before you pay anything. If you would like to go ahead, reply and say so.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
>
> If you would rather not hear from us again, reply "stop".

---

## 4. Getting started: six questions and your list

- Story date: 2026-12-17 10:20
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_client Sunrise Packaging Works
- Purpose: reply
- Prepared by: step 10: meena@sunrisepack.example wrote back
- Released by: step 11: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Thank you for going ahead. To start, please reply to this email with an answer to each of these:
>
> 1. Who should receive the reminders?
> 2. In which state is your main place of business?
> 3. Who looks after your accounts and filings? Write none if nobody does.
> 4. What is their email address? Write none if you have none, or do not want us to write to them.
> 5. May we send them the date that has passed if an acknowledgement does not reach us, yes or no?
> 6. At what address should our invoices be made out?
>
> Please also send your list of registrations, licences and filings as a spreadsheet, one line for each, with: what it is, who it is filed with or issued by, whether it is a filing or a licence, how often it comes round (none, monthly, quarterly, half yearly or yearly), the next date or the end date printed on the certificate, the registration or licence number, and the documents it needs. Copy them from your certificates and your last acknowledgements. A date we cannot read, such as "after Diwali", is asked about, never guessed.
>
> We never ask for a login or a password, and we do not file anything for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 5. Monthly GST return: due 20 January 2027

- Story date: 2026-12-21 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Monthly GST return
- Purpose: service
- Prepared by: step 39: the workflow reminder-run ran
- Released by: step 42: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Monthly GST return (GST portal) is due on 20 January 2027, and we have no acknowledgement for it yet.
>
> What to get ready: sales and purchase registers
> Registration or licence number on our list: GSTIN on file
> We read this date on https://gst-calendar.example/returns on 18 December 2026.
>
> When it is done, reply with the acknowledgement number or the licence number, and the day it was done, and we will keep it and stop reminding you. We do not file for you; your accountant or you do.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 6. Provident fund return: due 15 January 2027

- Story date: 2026-12-22 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 39: the workflow reminder-run ran
- Released by: step 42: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Provident fund return (Provident fund office) is due on 15 January 2027, and we have no acknowledgement for it yet.
>
> What to get ready: wage register
> Registration or licence number on our list: PF/PUN/0042
> We read this date on https://pf-dates.example/monthly on 18 December 2026.
>
> When it is done, reply with the acknowledgement number or the licence number, and the day it was done, and we will keep it and stop reminding you. We do not file for you; your accountant or you do.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 7. Provident fund return: still due 15 January 2027

- Story date: 2027-01-02 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 56: the workflow reminder-run ran
- Released by: step 57: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Provident fund return (Provident fund office) is due on 15 January 2027, and we still have no acknowledgement for it.
>
> What to get ready: wage register
> Registration or licence number on our list: PF/PUN/0042
> We read this date on https://pf-dates.example/monthly on 18 December 2026.
>
> If it has been done, reply with the acknowledgement number and the day. If not, now is the time to give the documents it needs to whoever files it for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 8. Monthly GST return: still due 20 January 2027

- Story date: 2027-01-06 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Monthly GST return
- Purpose: service
- Prepared by: step 59: the workflow reminder-run ran
- Released by: step 60: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Monthly GST return (GST portal) is due on 20 January 2027, and we still have no acknowledgement for it.
>
> What to get ready: sales and purchase registers
> Registration or licence number on our list: GSTIN on file
> We read this date on https://gst-calendar.example/returns on 18 December 2026.
>
> If it has been done, reply with the acknowledgement number and the day. If not, now is the time to give the documents it needs to whoever files it for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 9. Provident fund return: due 15 January 2027, nothing received

- Story date: 2027-01-09 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 62: the workflow reminder-run ran
- Released by: step 63: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Provident fund return (Provident fund office) is due on 15 January 2027. Nothing has reached us to show it was done.
>
> What to get ready: wage register
> Registration or licence number on our list: PF/PUN/0042
> We read this date on https://pf-dates.example/monthly on 18 December 2026.
>
> Reply with the acknowledgement number and the day when it is done. If you cannot get one of the documents it needs in time, tell us which, and we will tell your accountant if you have allowed it.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 10. Monthly GST return: due 20 January 2027, nothing received

- Story date: 2027-01-13 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Monthly GST return
- Purpose: service
- Prepared by: step 65: the workflow reminder-run ran
- Released by: step 66: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Monthly GST return (GST portal) is due on 20 January 2027. Nothing has reached us to show it was done.
>
> What to get ready: sales and purchase registers
> Registration or licence number on our list: GSTIN on file
> We read this date on https://gst-calendar.example/returns on 18 December 2026.
>
> Reply with the acknowledgement number and the day when it is done. If you cannot get one of the documents it needs in time, tell us which, and we will tell your accountant if you have allowed it.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 11. Provident fund return: last reminder, due 15 January 2027

- Story date: 2027-01-14 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 68: the workflow reminder-run ran
- Released by: step 69: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Provident fund return (Provident fund office) is due on 15 January 2027, and this is the last reminder we have for it before the date. Nothing has reached us.
>
> What to get ready: wage register
> Registration or licence number on our list: PF/PUN/0042
> We read this date on https://pf-dates.example/monthly on 18 December 2026.
>
> Reply with the acknowledgement number and the day the moment it is done. If the date has moved by a notification, send us the notification's number and the new date and we will record both.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 12. Sunrise Packaging Works: Provident fund return, due 15 January 2027

- Story date: 2027-01-16 10:10
- To: accounts@deshpande-co.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 71: the workflow reminder-run ran
- Released by: step 72: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Deshpande and Co,
>
> Sunrise Packaging Works asked us to keep their renewal and filing dates and allowed us to write to you if one passed without an acknowledgement reaching us. Provident fund return (Provident fund office) was due on 15 January 2027. We reminded them 4 times, and we have no acknowledgement on file.
>
> This may only mean that it was done and we were not told. We know nothing about whether it applies to them or what follows, and we are not asking you to act; we thought you would want to know.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 13. Provident fund return: no acknowledgement for 15 January 2027

- Story date: 2027-01-16 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Provident fund return
- Purpose: service
- Prepared by: step 71: the workflow reminder-run ran
- Released by: step 72: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Provident fund return (Provident fund office) was due on 15 January 2027, and nothing has reached us to show it was done. We sent you 4 reminders about it.
>
> If it was done, reply with the acknowledgement number or the licence number and the day, and we will record it. If it was not, please ask Deshpande and Co what happens next. We cannot tell you what follows a missed date, and we do not file for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 14. Monthly GST return: last reminder, due 20 January 2027

- Story date: 2027-01-19 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_item Monthly GST return
- Purpose: service
- Prepared by: step 78: the workflow reminder-run ran
- Released by: step 79: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> Monthly GST return (GST portal) is due on 20 January 2027, and this is the last reminder we have for it before the date. Nothing has reached us.
>
> What to get ready: sales and purchase registers
> Registration or licence number on our list: GSTIN on file
> We read this date on https://gst-calendar.example/returns on 18 December 2026.
>
> Reply with the acknowledgement number and the day the moment it is done. If the date has moved by a notification, send us the notification's number and the new date and we will record both.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 15. Sunrise Packaging Works: your dates, February 2027

- Story date: 2027-02-01 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_client Sunrise Packaging Works
- Purpose: service
- Prepared by: step 88: the workflow month-view ran
- Released by: step 89: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Meena Kulkarni,
>
> This is the register we keep for Sunrise Packaging Works as it stands on 1 February 2027. It lists every item we hold for you, grouped by what you may need to do about it.
>
> Next ninety days
>
> - 31 March 2027: Fire safety certificate (Fire office). Get ready: last inspection report
>
> Passed with no acknowledgement
>
> - 15 January 2027: Provident fund return (Provident fund office). Reply with its acknowledgement number and the day if it was done.
>
> Not yet checked, so we send no reminder on them
>
> - Monthly GST return (GST portal), the date we hold is 20 February 2027, not yet read on an official page.
> - Shop and establishment licence (Municipal shops office), the date we hold is 10 January 2028, not yet read on an official page.
>
> Dates to be read again, and so not reminded until they are
>
> - 31 January 2027: Quarterly TDS return (Income tax department), last read on 1 June 2026.
>
> Later
>
> Nothing after the next ninety days.
>
> If a certificate you hold is not here, send it and we will add it. If a date here is not what your certificate says, tell us before it comes near.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 16. Invoice INV/2026-27/0001 from Duedate Desk for January 2027

- Story date: 2027-02-02 10:10
- To: meena@sunrisepack.example
- From: con_desk
- About: rc_client Sunrise Packaging Works
- Purpose: service
- Prepared by: step 93: the workflow monthly-billing ran
- Released by: step 94: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Meena Kulkarni,
>
> Here is our invoice INV/2026-27/0001 for January 2027. It is dated 2 February 2027 and should be paid by 9 February 2027.
>
> - Monthly calendar service: ₹2,500
>
> Amount before GST: ₹2,500
> GST, as IGST: ₹450
> Amount to pay: ₹2,950
>
> This is what we did for you in January 2027:
>
> - A reminder about Provident fund return, sent when its date was 13 days away.
> - A reminder about Monthly GST return, sent when its date was 14 days away.
> - A reminder about Provident fund return, sent when its date was 6 days away.
> - A reminder about Monthly GST return, sent when its date was 7 days away.
> - A reminder about Provident fund return, sent when its date was 1 day away.
> - A reminder about Monthly GST return, sent when its date was 1 day away.
> - Closed on 19 January 2027: Monthly GST return, acknowledgement ARN-0119-7741.
>
> The PDF of the invoice is attached to this email.
>
> Pay to Duedate Desk, UPI duedate@okaxis and write INV/2026-27/0001 on the payment.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
