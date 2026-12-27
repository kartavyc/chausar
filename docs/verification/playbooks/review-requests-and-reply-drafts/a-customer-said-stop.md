# A customer asks to stop and is never asked again, even on a later list

Scenario `a-customer-said-stop` (tests/2-a-customer-said-stop.yaml), 19 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-02 10:20
- To: dev@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Dev Rao
- Purpose: follow_up
- Prepared by: step 4: the workflow request-run ran
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Dev Rao,
>
> Thank you for visiting Oak Street Hair Studio on 1 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio

---

## 2. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-02 10:20
- To: isha@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Isha Jain
- Purpose: follow_up
- Prepared by: step 4: the workflow request-run ran
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Isha Jain,
>
> Thank you for visiting Oak Street Hair Studio on 1 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio

---

## 3. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-05 10:10
- To: kiran@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Kiran Bhat
- Purpose: follow_up
- Prepared by: step 14: the workflow request-run ran
- Released by: step 16: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Kiran Bhat,
>
> Thank you for visiting Oak Street Hair Studio on 5 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio
