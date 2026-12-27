---
id: brand-questions
title: "Questions to start a campaign"
channel: email
audience: client
purpose: "Sent when a brand agrees. Asks the questions the brief is written from in the email itself; the answers are read into the form, checked in code and confirmed by the owner. The budget is entered by the owner, never read by a model."
subject: "Getting started: the questions for your brief"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To write the brief, please reply to this email with an answer to each of these:

1. Who approves drafts for you, and how many hours do they usually need to answer?
2. What exactly are we promoting, and where can people buy it or find it?
3. What is the campaign for: sales, store visits, sign-ups or awareness?
4. On what dates should the posts go live, from and to?
5. What may creators say about it, and what must they never say?
6. Can you send the product to each creator before they post?
7. Can you pay part of the creator budget before the creators post?

Please also tell us the total budget for the campaign, creators and our fee together, on a call or in a separate line. We keep it to ourselves: creators never see it.

Once we have your answers we will send you the brief as creators will read it, for your approval.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
