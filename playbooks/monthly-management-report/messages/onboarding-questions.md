---
id: onboarding-questions
title: Onboarding questions
channel: email
audience: client
purpose: Sent when a business agrees. Asks five questions in the email itself and lists the files to send first; the answers are read into the form, checked in code and confirmed by the owner.
subject: "Getting started: five questions and your first files"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To start, please reply to this email with an answer to each of these:

1. Who should receive the monthly report?
2. What name is printed at the top of your trial balance? A file that names another business is not read.
3. Will you also send the balances on your bank statements each month, so each bank ledger can be compared with them? Yes or no.
4. Which past month would you like us to report first, for example 2026-11?
5. What is your business address, as it should appear on our invoices to you?

For that month, please also send these files as you export them, without changing them:

- your trial balance for the month, with one row for each ledger, the group it sits in, the opening balance, the debits and credits of the month and the closing balance, each as a debit and a credit column,
- if you answered yes to question 3, a short sheet with the name of each bank ledger exactly as your books call it and the balance your bank statement shows on the last day of the month.

We never ask for your login or your password, for your accounting software or for your bank. You export the files yourself.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
