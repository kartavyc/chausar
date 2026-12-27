# Somebody answers only half of the questions

Scenario `half-the-answers` (tests/half-the-answers.yaml), 12 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: the letters come from the playbook's own templates, filled in by code from the records. The assistant writes three things in them: why a job may fit and what may be missing, the note to an employer, and the lines of a CV and its letter. Here no model wrote those either: they are scripted in the scenario file, as is what each reply was taken to mean. They show what code lets through, not how well a model writes. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. A place has opened for you at Kaveri Careers Desk

- Story date: 2027-01-05 10:20
- To: asha@verma.example
- From: con_desk
- About: js_client Asha Verma
- Purpose: service
- Prepared by: step 5: the workflow desk-round ran
- Released by: step 6: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Asha Verma,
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

## 2. Five questions before we look for you

- Story date: 2027-01-05 10:30
- To: asha@verma.example
- From: con_desk
- About: js_client Asha Verma
- Purpose: reply
- Prepared by: step 7: asha@verma.example wrote back
- Released by: step 8: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Asha Verma,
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

## 3. Nearly there: what we still need from you

- Story date: 2027-01-05 10:40
- To: asha@verma.example
- From: con_desk
- About: js_client Asha Verma
- Purpose: reply
- Prepared by: step 9: asha@verma.example wrote back
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Asha Verma,
>
> Thank you for your answers. We cannot go on without this:
>
> - Please tell us where you work now. We keep away from them, and until we know we write to no employer for you.
>
> Please put it in a reply together with the answers you already gave, so that we have them in one place.
>
> Regards,
> Farah Iqbal
> Kaveri Careers Desk
