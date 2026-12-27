---
id: business-intro
title: "First note to a business"
channel: email
audience: prospect
purpose: "One personal note to a local business found through its own public page, saying what the desk does and what it never does. Sent once per business, ever."
subject: "Answering the reviews at {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.name }} through {{ fields.found_through? }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that helps local businesses with the reviews on their Google profile, in two plain ways.

First, we write to the customers on your own visit list, the ones who agreed to hear from you after a visit, and ask each of them for an honest review, the same words to everyone, from your own mailbox. Second, you send us the reviews that arrive and we draft a reply to each one for you to read, change and post yourself.

There are things we will not do, and I would rather say them now. We do not ask only the customers who seemed happy, we give nothing in return for a review, we do not write reviews, and we never post for you. The platform's own policy for reviews forbids the first two.

If that sounds useful, reply with the kind of business you run, how many customers you see in a week, whether you manage your own Google profile, and whether your customers agree to be contacted after a visit.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop" and we will not write again.
