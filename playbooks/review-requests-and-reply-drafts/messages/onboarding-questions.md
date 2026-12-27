---
id: onboarding-questions
title: "Onboarding questions"
channel: email
audience: client
purpose: "The five questions we need answered before we start, and what else is needed."
subject: "Five questions before we start at {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. Please answer these five questions in one reply, numbered.

1. Who should receive our letters and approve the replies?
2. What is your link for writing a review, from your own Google profile? In your profile you can choose to get more reviews and copy the link.
3. Does every customer on your visit list agree to be contacted after a visit, yes or no?
4. In which state is your main place of business?
5. At what address should our invoices be made out?

We also need two things from you. We will connect your own business mailbox with you and mark it as yours, so that every request reaches your customers from you and not from us. And please send your visit list as a sheet, with the columns Name, Email, Visit date, Bill or booking number, Agreed to be contacted and Staff or family. Nobody is asked until both are in.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
