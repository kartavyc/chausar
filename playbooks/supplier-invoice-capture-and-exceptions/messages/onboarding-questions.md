---
id: onboarding-questions
title: Onboarding questions
channel: email
audience: client
purpose: Sent when a business agrees. Asks six questions in the email itself and lists the files to send first; the answers are read into the form, checked in code and confirmed by the owner.
subject: "Getting started: six questions and your first files"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To start, please reply to this email with an answer to each of these:

1. Who should receive the monthly report?
2. What is your own GSTIN, all fifteen characters?
3. Who files your GST returns?
4. Would you like the list of supplier bills unpaid for a long time? If yes, we need your payables list each month as well.
5. Which past month would you like us to check first, for example 2026-11?
6. What is your business address, as it should appear on our invoices to you?

For that month, please also send these files as you download them, without changing them:

- your purchase register for the month, from the software you keep your books in,
- the GSTR-2B for the month, the Excel file from the GST portal,
- your list of unpaid supplier bills, if you answered yes to question 4.

We never ask for your login or your password, for the portal or for your books. You download the files yourself.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
