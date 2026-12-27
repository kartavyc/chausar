---
id: onboarding-questions
title: "Onboarding questions"
channel: email
audience: client
purpose: "Sent when a client agrees. Asks six questions in the email itself and says what to send first; the answers are read into the form, checked in code and confirmed by the owner."
subject: "Getting started: six questions and your list"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To start, please reply to this email with an answer to each of these:

1. Who should receive the reminders?
2. In which state is your main place of business?
3. Who looks after your accounts and filings? Write none if nobody does.
4. What is their email address? Write none if you have none, or do not want us to write to them.
5. May we send them the date that has passed if an acknowledgement does not reach us, yes or no?
6. At what address should our invoices be made out?

Please also send your list of registrations, licences and filings as a spreadsheet, one line for each, with: what it is, who it is filed with or issued by, whether it is a filing or a licence, how often it comes round (none, monthly, quarterly, half yearly or yearly), the next date or the end date printed on the certificate, the registration or licence number, and the documents it needs. Copy them from your certificates and your last acknowledgements. A date we cannot read, such as "after Diwali", is asked about, never guessed.

We never ask for a login or a password, and we do not file anything for you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
