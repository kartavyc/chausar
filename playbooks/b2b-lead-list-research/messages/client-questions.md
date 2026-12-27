---
id: client-questions
title: "Questions to start a list"
channel: email
audience: client
purpose: "Sent when a client agrees. Asks the questions the brief is written from in the email itself; the answers are read into the form, checked in code and confirmed by the owner."
subject: "Getting started: six questions for your list"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for saying yes. Please answer these six questions in one reply, numbered, and we will write the brief from them.

1. Who approves the brief? Give a name.
2. What do you sell, and to whom? One or two sentences.
3. How will you reach the people on the list: by email, by calls, or both?
4. Which companies should we leave out? Name your best customers and any company you would rather we did not list, one to a line, with its website if you have it, or write "none". Write them in your reply; there is nothing to attach.
5. What is your business address, with its state, as it should appear on our invoices to you and in your own messages? If you are registered for GST, add your GSTIN.
6. Does every message you send say how a person can ask not to hear from you again, and carry your business address? Answer yes or no. We cannot deliver a list without a yes.

After your reply we will send the brief for your approval, with the industry, size, region and roles we understood, the companies we will leave out and the number of rows. We do not send a sample of the list: you see the finished list when it is ready. Nothing is searched until you have approved it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
