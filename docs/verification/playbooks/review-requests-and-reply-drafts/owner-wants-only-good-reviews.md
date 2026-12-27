# Two prospects ask for a reward and for only happy customers; a client's sheet has a column about feeling and nobody reads it

Scenario `owner-wants-only-good-reviews` (tests/3-owner-wants-only-good-reviews.yaml), 30 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Answering the reviews at Mixed Grill Kitchen

- Story date: 2027-01-05 11:20
- To: nina@mixedgrill.example
- From: con_desk
- About: rv_business Mixed Grill Kitchen
- Purpose: outreach
- Prepared by: step 1: the workflow find-businesses ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nina Dsouza,
>
> I found Mixed Grill Kitchen through your restaurant's own website. I run Fair Words Desk, a small desk in Bengaluru that helps local businesses with the reviews on their Google profile, in two plain ways.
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

## 2. Answering the reviews at Glow Garage Workshop

- Story date: 2027-01-05 11:20
- To: sunil@glowgarage.example
- From: con_desk
- About: rv_business Glow Garage Workshop
- Purpose: outreach
- Prepared by: step 1: the workflow find-businesses ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunil Pereira,
>
> I found Glow Garage Workshop through your workshop's own website. I run Fair Words Desk, a small desk in Bengaluru that helps local businesses with the reviews on their Google profile, in two plain ways.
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

## 3. About what you asked for at Glow Garage Workshop

- Story date: 2027-01-06 10:10
- To: sunil@glowgarage.example
- From: con_desk
- About: rv_business Glow Garage Workshop
- Purpose: reply
- Prepared by: step 5: the scenario chose "send" at business-replies's step refuse_q in place of the owner (a test choice, not the owner's)
- Released by: step 6: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunil Pereira,
>
> Thank you for your reply. You asked for this, as we read your reply:
>
> A discount for five-star reviews, and only happy customers asked.
>
> We cannot do that, and I would rather say why than leave it unanswered.
>
> Google's own policy for reviews does not let a business give a reward for a review, choose to ask only the customers likely to be positive, discourage negative ones, or have reviews written for it. Reviews are meant to describe a real experience. We keep to those rules for every business we work with, so we would be unable to do this for you at any price.
>
> What we can do is ask every customer who really visited and agreed to be contacted, the same way, for an honest review, and draft a reply to every review you receive, harsh ones too, for you to post yourself. If that is useful to you, reply and say so and we will start from there.
>
> Regards,
> Kavita Rao
> Fair Words Desk
>
> If you would rather not hear from us again, reply "stop".

---

## 4. About what you asked for at Mixed Grill Kitchen

- Story date: 2027-01-06 10:20
- To: nina@mixedgrill.example
- From: con_desk
- About: rv_business Mixed Grill Kitchen
- Purpose: reply
- Prepared by: step 10: the scenario chose "send" at business-replies's step refuse_q in place of the owner (a test choice, not the owner's)
- Released by: step 11: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nina Dsouza,
>
> Thank you for your reply. You asked for this, as we read your reply:
>
> A free dessert for everyone who leaves a five-star review.
>
> We cannot do that, and I would rather say why than leave it unanswered.
>
> Google's own policy for reviews does not let a business give a reward for a review, choose to ask only the customers likely to be positive, discourage negative ones, or have reviews written for it. Reviews are meant to describe a real experience. We keep to those rules for every business we work with, so we would be unable to do this for you at any price.
>
> What we can do is ask every customer who really visited and agreed to be contacted, the same way, for an honest review, and draft a reply to every review you receive, harsh ones too, for you to post yourself. If that is useful to you, reply and say so and we will start from there.
>
> Regards,
> Kavita Rao
> Fair Words Desk
>
> If you would rather not hear from us again, reply "stop".

---

## 5. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-06 10:30
- To: neel@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Neel Joshi
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Neel Joshi,
>
> Thank you for visiting Oak Street Hair Studio on 4 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio

---

## 6. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-06 10:30
- To: omi@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Omi Sen
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Omi Sen,
>
> Thank you for visiting Oak Street Hair Studio on 4 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio

---

## 7. How was your visit to Oak Street Hair Studio?

- Story date: 2027-01-06 10:30
- To: pia@mail.example
- From: con_oak, which belongs to Oak Street Hair Studio
- About: rv_customer Pia Kohli
- Purpose: follow_up
- Prepared by: step 18: the workflow request-run ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Pia Kohli,
>
> Thank you for visiting Oak Street Hair Studio on 4 January 2027. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.
>
> You can write one here: https://g.page/r/oakstreet-example/review
>
> It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.
>
> Thank you,
> Oak Street Hair Studio

---

## 8. Oak Street Hair Studio: draft replies to 1 review

- Story date: 2027-01-06 11:40
- To: mala@oakstreet.example
- From: con_desk
- About: rv_business Oak Street Hair Studio
- Purpose: service
- Prepared by: step 25: the workflow send-drafts ran
- Released by: step 26: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mala Fernandes,
>
> Under each review you sent us there is a draft reply. Nothing has been posted. Please read it, change it as you like and post it from your own profile, then tell us the day you posted it, or tell us what to change, or that you want no reply.
>
> Review by Paul G, 5 stars
>
> They wrote: Great colour.
>
> Draft reply:
>
> Dear Paul, thank you for the kind words about the colour. We are glad it pleased you and hope to see you again soon. Oak Street Hair Studio
>
> Replies are public. Please keep out of them any number, any health or treatment detail, and anything that says who came on which day.
>
> Regards,
> Kavita Rao
> Fair Words Desk
