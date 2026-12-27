# From the sign-up form to the last letter

Scenario `the-story` (tests/the-story.yaml), 92 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: the letters come from the playbook's own templates, filled in by code from the records. The assistant writes three things in them: why a job may fit and what may be missing, the note to an employer, and the lines of a CV and its letter. Here no model wrote those either: they are scripted in the scenario file, as is what each reply was taken to mean. They show what code lets through, not how well a model writes. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Members of Vasanth College Alumni Circle who are thinking of changing jobs

- Story date: 2026-12-16 15:40
- To: lakshmi@vasanth-alumni.example
- From: con_desk
- About: js_place Vasanth College Alumni Circle
- Purpose: partnership
- Prepared by: step 1: the workflow find-places ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Lakshmi Narayan,
>
> I came across Vasanth College Alumni Circle through your page for alumni who are changing careers. I run Kaveri Careers Desk. We help people who have a job look for the next one: we find openings that fit, prepare the papers for the ones they choose, and keep track of it all. They approve every word, and they send each application themselves.
>
> Some of your members may be thinking of moving and have no evenings left to look. If you think so too, you could pass on our form: https://kaveri-careers.example/join. It says what we keep and asks only what we need. Please do not send us a list of names; whoever is interested can come to us.
>
> There is nothing to sign and nothing in it for you except, I hope, a few members in better jobs. I am glad to answer questions first.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk
>
> This is the only note we will send. If you would rather not hear from us again, reply "stop".

---

## 2. A place has opened for you at Kaveri Careers Desk

- Story date: 2026-12-16 15:50
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 14: the workflow desk-round ran
- Released by: step 15: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> You filled in our form because you are thinking of changing jobs. We have room for you now.
>
> Before we begin we need your clear agreement to this:
>
> Kaveri Careers Desk keeps what I tell them about my work, and writes to me by email about my job search, until I tell them to stop. I can stop at any time and have my details erased.
>
> If that is all right with you, please answer with the one word "yes". If it is not, or you have already found something, tell us and we will leave you in peace.
>
> What comes next is five questions. Nothing is written or sent about you until you have seen a profile made from your answers and said that it is right.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk
>
> If you would rather not hear from us at all, reply "stop".

---

## 3. Five questions before we look for you

- Story date: 2026-12-16 16:00
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: reply
- Prepared by: step 16: nisha@rao-family.example wrote back
- Released by: step 17: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Thank you. Please answer these in a reply, in your own words. Short is fine.
>
> 1. Which jobs do you want, by their usual names? One to three.
> 2. Where could you work? Cities, or from home.
> 3. Where do you work now? We ask so that we can keep away from them. Write "nowhere" if you are between jobs.
> 4. What is your employer's web address?
> 5. What have you done that a new employer should know? Two to six plain sentences, with the figures you are sure of.
>
> Please write only what is true. We use your sentences as they are, and you may be asked about every one of them in an interview.
>
> Do not send us passwords, identity numbers or bank details. We never need them.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 4. Is this you? Please check your profile

- Story date: 2026-12-16 16:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: reply
- Prepared by: step 19: the scenario chose "store" at client-replies's step confirm_answers in place of the owner (a test choice, not the owner's)
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> This is everything we would use to look for jobs and write your papers:
>
> - I ran the billing product for 3 years
> - We cut refund time by 18% using SQL
> - Roles: Product Manager
> - Cities: Bengaluru
>
> Please read it slowly. If all of it is true and nothing important is missing, answer "yes".
>
> If a line is wrong or missing, tell us which and how it should read. We will change it and show it to you again.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 5. 2 jobs for you to look at

- Story date: 2026-12-17 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 29: the workflow desk-round ran
- Released by: step 30: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Product Manager, Payments, Orbit Labs, Bengaluru
> Why it may fit: They want somebody who has run a billing product, and you have for three years.
> What you may lack, or what the advertisement does not say: It asks for three days a week in the office. 
> Read it here: https://job-boards.greenhouse.io/orbitlabs/jobs/4011
>
> Product Manager, Meridian Foods, Bengaluru
> Why it may fit: You know how a product is run. The app is for shoppers, which would be new.
> What you may lack, or what the advertisement does not say: It asks for two years with a consumer app. 
> Read it here: https://job-boards.greenhouse.io/meridianfoods/jobs/77
>
> Please tell us which of them you want, by the name of the employer, and which you do not. A few words on why not help us to look better next time.
>
> We prepare papers only for the ones you choose. Choosing none is fine too.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 6. Your papers for Product Manager, Payments at Orbit Labs

- Story date: 2026-12-17 10:20
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 35: the workflow desk-round ran
- Released by: step 36: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: CV v1 1f0cf54b.pdf (1 KB), Cover letter v1 81454425.pdf (1 KB)

> Hello Nisha Rao,
>
> Your papers for Product Manager, Payments at Orbit Labs are attached. Every line about you comes from the profile you said was right.
>
> Please have this ready, the form may ask for it:
> - Your notice period
> - A copy of this CV
>
> Please read both. If you would be glad to be asked about every line, answer "yes". If something should change, tell us what.
>
> They go nowhere until you say yes, and after that it is you who sends them.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 7. Ready to send: Product Manager, Payments at Orbit Labs

- Story date: 2026-12-17 10:30
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 38: the workflow desk-round ran
- Released by: step 39: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: CV v1 1f0cf54b.pdf (1 KB), Cover letter v1 81454425.pdf (1 KB)

> Hello Nisha Rao,
>
> The papers you said yes to are attached once more, and they are final. Please send the application yourself:
>
> https://job-boards.greenhouse.io/orbitlabs/jobs/4011
>
> A few things that help:
> - Check that the address in your browser is the employer's own site before you type anything.
> - If the form asks something your papers do not answer, answer it truthfully or ask us.
> - If anybody asks you for money to apply, stop, and tell us.
>
> When you have sent it, tell us so in a reply, and we will keep track of it from there.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 8. May this go to Orbit Labs in your name?

- Story date: 2026-12-17 10:40
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 46: the workflow write-to-employer ran
- Released by: step 47: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> You chose the job at Orbit Labs. We found somebody there who may read a short note, Dev Menon. This is the whole of it:
>
> Subject: Product Manager, Payments: my application
>
> Hello Dev Menon,
>
> I have applied for the job of Product Manager, Payments. Your advertisement asks for somebody who has run a billing or payments product. I ran the billing product for 3 years, and we cut refund time by 18% using SQL.
>
> Would a short conversation make sense?
>
> Nisha Rao
>
> It would leave from your own mailbox, once, and the answer would come to you. If you are happy with every word, answer "yes". If not, tell us what to change. If you would rather not write to them at all, say so, and nothing is sent.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 9. Product Manager, Payments: my application

- Story date: 2026-12-17 10:50
- To: dev@orbitlabs.example
- From: con_nisha, which belongs to Nisha Rao
- About: candidate Nisha Rao
- Purpose: job_application
- Prepared by: step 48: nisha@rao-family.example wrote back
- Released by: step 49: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dev Menon,
>
> I have applied for the job of Product Manager, Payments. Your advertisement asks for somebody who has run a billing or payments product. I ran the billing product for 3 years, and we cut refund time by 18% using SQL.
>
> Would a short conversation make sense?
>
> Nisha Rao

---

## 10. Orbit Labs would like to talk to you

- Story date: 2026-12-18 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 52: dev@orbitlabs.example wrote back
- Released by: step 55: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Orbit Labs answered and would like to talk. They offer 22 December 2026 at 11:00, Video call.
>
> Can you make it? If so, answer "yes", and we will put it in the plan and send you notes to prepare.
>
> If you cannot, tell us when you could, with the day and the hours. We will not accept or refuse anything for you.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 11. In the plan: Orbit Labs, Tue 22 Dec 2026, 11:00

- Story date: 2026-12-18 10:20
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 57: the workflow desk-round ran
- Released by: step 58: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Your conversation with Orbit Labs is in the plan for Tue 22 Dec 2026, 11:00.
>
> Two small things, please:
> - Answer the employer's email yourself and tell them the time suits you. It came to your mailbox, and they should hear it from you.
> - Answer "yes" to us when you have done that. We then send you notes to prepare.
>
> If the time changes, tell us the new one, and forward what they wrote.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 12. Notes for your conversation with Orbit Labs

- Story date: 2026-12-18 10:30
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 61: the workflow desk-round ran
- Released by: step 62: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> These notes come from the advertisement and from your own profile, and from nowhere else.
>
> What to bring up:
> - Tell them how you ran the billing product. They ask for this: "You have run a billing or payments product".
>
> Think of one real example for each point before you go. If you do not know something, say so; it is a better answer than a guess.
>
> You do not have to tell them what you earn now.
>
> Afterwards, tell us in a line or two how it went.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 13. Your week with Kaveri Careers Desk

- Story date: 2026-12-21 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 64: the workflow weekly-report ran
- Released by: step 65: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Your week, 2026-12-14 to 2026-12-20
>
> Emails sent: 1
> - Email to Orbit Labs about Product Manager, Payments
>
> Applications sent: 0
>
> Applications you told us about: 1
> As you told us. We have not checked these.
> - Product Manager, Payments at Orbit Labs
>
> Replies: 1
> - Reply from Orbit Labs
>
> Interviews: 1
> - Product Manager, Payments at Orbit Labs, confirmed for Tue 22 Dec 2026, 11:00
>
> Roles shown to you: 2
> - Product Manager, Payments at Orbit Labs
> - Product Manager at Meridian Foods
>
> If something here is not as you remember it, tell us. The records are yours too.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 14. About our fee

- Story date: 2026-12-22 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 72: the workflow say-the-fee ran
- Released by: step 73: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> You have seen how we work by now: your profile, the jobs we found and the papers we wrote. This is what it costs:
>
> Our help costs 3,000 rupees once, for as long as you look.
>
> It is for our help with your search. It does not buy a job or an interview, and nobody can sell you one.
>
> If you agree, answer "yes" and add the postal address and the state for the invoice, which then follows. If you do not, tell us, and we will part as friends; you keep every paper we made for you.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 15. Your message reached us

- Story date: 2026-12-25 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 78: the workflow desk-round ran
- Released by: step 79: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> Thank you for telling us. I am reading your message myself and will answer you personally. Until then nothing new is sent to any employer for you.
>
> Farah Iqbal
> Kaveri Careers Desk

---

## 16. Invoice INV/2026-27/0001 from Kaveri Careers Desk

- Story date: 2027-01-03 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: service
- Prepared by: step 81: the workflow bill-agreed-fees ran
- Released by: step 82: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attached: Invoice INV-2026-27-0001.pdf (1 KB)

> Hello Nisha Rao,
>
> Here is invoice INV/2026-27/0001 of 3 January 2027, for the fee you agreed to on 22 December 2026.
>
> To pay: ₹3,000, by 10 January 2027.
>
> Please pay to: Kaveri Careers Desk, UPI kaveri@okaxis. Quote INV/2026-27/0001.
>
> Pay only to these details. If you get a message from anybody with other details, do not pay, and call me.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk

---

## 17. We have stopped, and what happens to your details

- Story date: 2027-01-05 10:10
- To: nisha@rao-family.example
- From: con_desk
- About: js_client Nisha Rao
- Purpose: reply
- Prepared by: step 87: the scenario chose "stop" at client-replies's step stop in place of the owner (a test choice, not the owner's)
- Released by: step 89: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Rao,
>
> As you asked, we have stopped. No more jobs are looked for, and nothing more is sent to any employer.
>
> Once this letter has left we erase your profile, your answers, the papers we made, the list of jobs and our letters to each other from our system. If you want to keep your CV and letters, save them from your mail now.
>
> What stays is your invoice with your name and address, because our accounts are kept for 8 years.
> Also kept is a one-way mark of your address, so that we never write to you again by mistake. Nobody can read your address from it. Copies in backups go when the backups are replaced.
>
> If you connected your mailbox with us, I am disconnecting it today. You can also take our access away yourself in the security settings of your mail account.
>
> Thank you for trusting us with this. I wish you well.
>
> Farah Iqbal
> Kaveri Careers Desk
