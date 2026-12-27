# A clinic is found, agrees, and the desk asks its customers and drafts its replies for a month

Scenario `the-story` (tests/1-the-story.yaml), 58 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Answering the reviews at Bright Smile Dental Clinic

- Story date: 2026-12-16 15:40
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: outreach
- Prepared by: step 1: the workflow find-businesses ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> I found Bright Smile Dental Clinic through your clinic's own website. I run Fair Words Desk, a small desk in Bengaluru that helps local businesses with the reviews on their Google profile, in two plain ways.
>
> First, we write to the customers on your own visit list, the ones who agreed to hear from you after a visit, and ask each of them for an honest review, the same words to everyone, from your own mailbox. Second, you send us the reviews that arrive and we draft a reply to each one for you to read, change and post yourself.
>
> There are things we will not do, and I would rather say them now. We do not ask only the customers who seemed happy, we give nothing in return for a review, we do not write reviews, and we never post for you. The platform's own policy for reviews forbids the first two.
>
> If that sounds useful, reply with the kind of business you run, how many customers you see in a week, whether you manage your own Google profile, and whether your customers agree to be contacted after a visit.
>
> Regards,
> Kavita Rao
> Fair Words Desk
>
> If you would rather not hear from us again, reply "stop" and we will not write again.

---

## 2. What we would do with the reviews at Bright Smile Dental Clinic

- Story date: 2026-12-16 15:50
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: reply
- Prepared by: step 4: the scenario chose "send" at business-replies's step send_q in place of the owner (a test choice, not the owner's)
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> Thank you for telling us about Bright Smile Dental Clinic. Here is what we would do.
>
> 1. You send us your visit list as a sheet, one row for each visit: the customer's name and email, the day, your bill or booking number, whether they agreed to be contacted after the visit, and whether they are staff or family. We read only those columns, and we tell you about any other column we left unread.
> 2. Each working morning we prepare a request for every customer on the list who really visited, agreed, is not staff or family, and visited within the last 14 days. The words are the same for everyone and ask for an honest review, good or bad. We read nothing about how a customer felt, because we never choose who to ask by it.
> 3. The requests leave from your own mailbox, after we have approved each one word for word. A customer who replies "stop" is never written to again.
> 4. You send us the reviews that arrive on your profile as a sheet. For each one, five stars or one, we draft a reply. Where a review names a health or private matter we draft only a plain thanks that confirms nothing, and ask you to write your own words.
> 5. You read the drafts, change them as you like and post them yourself. You tell us the day, and we keep it. We never sign in to your profile.
> 6. On the first of each month you get one letter: requests sent, customers not asked and why, reviews received by stars, and where each reply stands.
>
> We cannot promise a number of reviews or a rating. We give no reward for a review and we write no review. The platform's policy forbids those, and we will decline if asked.
>
> Price
>
> ₹6,000 a month. GST of 18 percent is added to it. For the month you start and the month you leave, the fee is charged only for the days we work for you.
>
> Before you pay anything, we will draft replies to two of your real reviews so you can read the tone against your own. If you would like to go ahead, reply and say so.
>
> Regards,
> Kavita Rao
> Fair Words Desk
>
> If you would rather not hear from us again, reply "stop".

---

## 3. Five questions before we start at Bright Smile Dental Clinic

- Story date: 2026-12-17 10:10
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: reply
- Prepared by: step 7: neha@brightsmile.example wrote back
- Released by: step 8: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> Thank you for going ahead. Please answer these five questions in one reply, numbered.
>
> 1. Who should receive our letters and approve the replies?
> 2. What is your link for writing a review, from your own Google profile? In your profile you can choose to get more reviews and copy the link.
> 3. Does every customer on your visit list agree to be contacted after a visit, yes or no?
> 4. In which state is your main place of business?
> 5. At what address should our invoices be made out?
>
> We also need two things from you. We will connect your own business mailbox with you and mark it as yours, so that every request reaches your customers from you and not from us. And please send your visit list as a sheet, with the columns Name, Email, Visit date, Bill or booking number, Agreed to be contacted and Staff or family. Nobody is asked until both are in.
>
> Regards,
> Kavita Rao
> Fair Words Desk

---

## 4. How was your visit to Bright Smile Dental Clinic?

- Story date: 2026-12-18 10:10
- To: anita@mail.example
- From: con_bright, which belongs to Bright Smile Dental Clinic
- About: rv_customer Anita Das
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 22: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anita Das,
>
> Thank you for visiting Bright Smile Dental Clinic on 17 December 2026. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/brightsmile-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Bright Smile Dental Clinic

---

## 5. How was your visit to Bright Smile Dental Clinic?

- Story date: 2026-12-18 10:10
- To: arjun@mail.example
- From: con_bright, which belongs to Bright Smile Dental Clinic
- About: rv_customer Arjun Menon
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 22: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Arjun Menon,
>
> Thank you for visiting Bright Smile Dental Clinic on 17 December 2026. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/brightsmile-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Bright Smile Dental Clinic

---

## 6. How was your visit to Bright Smile Dental Clinic?

- Story date: 2026-12-18 10:10
- To: karan@mail.example
- From: con_bright, which belongs to Bright Smile Dental Clinic
- About: rv_customer Karan Bhatt
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 22: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Karan Bhatt,
>
> Thank you for visiting Bright Smile Dental Clinic on 16 December 2026. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/brightsmile-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Bright Smile Dental Clinic

---

## 7. How was your visit to Bright Smile Dental Clinic?

- Story date: 2026-12-18 10:10
- To: lakshmi@mail.example
- From: con_bright, which belongs to Bright Smile Dental Clinic
- About: rv_customer Lakshmi Iyer
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 22: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Lakshmi Iyer,
>
> Thank you for visiting Bright Smile Dental Clinic on 17 December 2026. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/brightsmile-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Bright Smile Dental Clinic

---

## 8. Bright Smile Dental Clinic: draft replies to 3 reviews

- Story date: 2026-12-19 10:10
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: service
- Prepared by: step 36: the workflow send-drafts ran
- Released by: step 37: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> Under each review you sent us there is a draft reply. Nothing has been posted. Please read it, change it as you like and post it from your own profile, then tell us the day you posted it, or tell us what to change, or that you want no reply.
>
> Review by Hema R, 2 stars
>
> They wrote: Parking is hard and the room was warm.
>
> Draft reply:
>
> Dear Hema, thank you for telling us about the parking and the warmth of the room. We will pass both on to the people who can improve them, and we would be glad to hear anything else you want to share. Bright Smile Dental Clinic
>
> Review by Anita D, 1 star
>
> They wrote: Waited an hour and nobody told us why.
>
> Draft reply:
>
> Dear Anita, we are sorry that you waited so long and were not told why. That is not the experience we want anyone to have, and we would like to hear more from you. Please contact the clinic directly so that we can listen properly. Bright Smile Dental Clinic
>
> Review by Arjun M, 5 stars
>
> They wrote: Quick and friendly, the front desk was lovely.
>
> Draft reply:
>
> Dear Arjun, thank you for the kind words about our front desk. It means a great deal to the team, and we hope to see you again. Warm regards, Bright Smile Dental Clinic
>
> Replies are public. Please keep out of them any number, any health or treatment detail, and anything that says who came on which day.
>
> Regards,
> Kavita Rao
> Fair Words Desk

---

## 9. Bright Smile Dental Clinic: draft replies to 1 review

- Story date: 2026-12-21 10:10
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: service
- Prepared by: step 47: the workflow send-drafts ran
- Released by: step 48: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> Under each review you sent us there is a draft reply. Nothing has been posted. Please read it, change it as you like and post it from your own profile, then tell us the day you posted it, or tell us what to change, or that you want no reply.
>
> Review by Anita D, 1 star
>
> They wrote: Waited an hour and nobody told us why.
>
> Draft reply:
>
> Dear Anita, we are sorry about the long wait and that nobody explained it. Please contact the clinic directly so that we can hear more. Bright Smile Dental Clinic
>
> Replies are public. Please keep out of them any number, any health or treatment detail, and anything that says who came on which day.
>
> Regards,
> Kavita Rao
> Fair Words Desk

---

## 10. Bright Smile Dental Clinic: your reviews and requests, to 1 January 2027

- Story date: 2027-01-01 10:10
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: service
- Prepared by: step 53: the workflow month-report ran
- Released by: step 54: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dr Neha Hegde,
>
> This is your first report. It covers everything we recorded since you started with us, up to 1 January 2027.
>
> Customers
>
> Visits on the lists you sent us: 10
> - Requests that were sent: 4
> - Not asked: 6, which is
>   - no agreement to be contacted on the list: 1
>   - staff, family or a friend of staff: 1
>   - no bill or booking number, or no day: 1
>   - visit longer ago than 14 days: 1
>   - no email: 1
>   - already asked, or asked us to stop: 1
> - Not yet sent, waiting for a day or for the request to be approved, or held back before it left: 0
>
> Every customer who could be asked got the same request. We never choose by how a customer seemed to feel, and we never offer anything for a review.
>
> Reviews you sent us
>
> Received: 3
> - Five stars: 1
> - Four stars: 0
> - Three stars: 0
> - Two stars: 1
> - One star: 1
> Average: 2.7 stars, for these reviews only. It is not the rating your whole profile shows.
>
> Where the replies stand, for these reviews
> - Posted by you: 1
> - A draft or plain thanks is waiting for you: 1
> - You chose no reply, or it was a repeat: 1
> - Not yet drafted: 0
>
> Waiting for you
> - Anita D, 1 star, written 18 December 2026
>
> A review is counted in the letter of the period when we recorded it, and shown as it stands today. We count only the reviews and visit lists you sent us, and we cannot promise a number of reviews or stars.
>
> Regards,
> Kavita Rao
> Fair Words Desk

---

## 11. Invoice INV/2026-27/0001 from Fair Words Desk for December 2026

- Story date: 2027-01-02 10:10
- To: neha@brightsmile.example
- From: con_desk
- About: rv_business Bright Smile Dental Clinic
- Purpose: service
- Prepared by: step 57: the workflow monthly-billing ran
- Released by: step 58: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Dr Neha Hegde,
>
> Our invoice INV/2026-27/0001 for December 2026 is below. We dated it 2 January 2027 and ask that it be settled by 9 January 2027.
>
> - Monthly review desk, 14 of 31 days (18 December 2026 to 31 December 2026), charged ₹2,709.68
>
> Total before GST: ₹2,709.68
> GST on it (IGST): ₹487.74
> Total to settle: ₹3,197.42
>
> This is what we did for you in December 2026:
>
> - Review requests sent to your customers from your own mailbox: 4
> - Draft replies prepared for the reviews you sent us: 3
>
> The fee is the same whatever the number of reviews, and nothing in it depends on stars.
>
> The invoice also comes as a PDF, attached.
>
> To settle it, pay to Fair Words Desk, UPI fairwords@okaxis and put INV/2026-27/0001 in the reference.
>
> Regards,
> Kavita Rao
> Fair Words Desk
