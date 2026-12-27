---
id: onboarding-questions
title: Onboarding questions
channel: email
audience: client
purpose: Sent when a client agrees. Asks the onboarding questions in the email itself; their answers are read into the form, checked in code and confirmed by the owner.
subject: "Getting started: five questions and your invoice list"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To begin, please answer each of these in a reply to this email:

1. Who should we speak to about invoices?
2. Is your business registered on Udyam as a micro or small enterprise?
3. How should reminders sound, warm, neutral or formal?
4. Whose name should sign the reminders?
5. Who at your customers may we write to, and who should we never contact?

Please also send your list of unpaid invoices as a spreadsheet, with for each invoice: the number, the customer, the contact's email, whether the customer is a business, the invoice date, the due date, the amount, anything already paid, and whether you hold delivery proof. An export from Tally or Zoho Books is fine.

Once we have your list we will send it back for you to confirm, and then arrange a short call to connect your mailbox. We never ask for your password.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
