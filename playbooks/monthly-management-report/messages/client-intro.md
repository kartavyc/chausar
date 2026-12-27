---
id: client-intro
title: First note to a business an accountant introduced
channel: email
audience: prospect
purpose: Our first note to a business whose accountant named them to us. Ask the owner before sending.
subject: "{{ referred_by.firm }} suggested we write about your monthly numbers"
approval: always
variables: [fields, params, referred_by]
---
Hello {{ fields.contact_name? }},

{{ referred_by.name? }} at {{ referred_by.firm }} suggested I write to you. I run {{ params.business_name }} in {{ params.city }}, and we prepare a monthly report for businesses like {{ fields.business_name }} from the trial balance their accountant already keeps.

You send us the trial balance as your software exports it, and we send you one report: the month's profit and loss with last month beside it, your margins, the largest expenses, cash, what is owed to and by you, and how each bank ledger compares with the balance on your bank statement. Each figure names its row in your file, and the report says it is management information and unaudited.

If that would help, reply with which accounting software you keep your books in, who keeps them, whether they are up to date to the end of each month, and whether a trial balance could be sent to us in the first days of the next month. If your books are months behind, or you are looking for an audit or tax advice, we are not the right desk.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would prefer not to hear from us, reply "stop" and nothing more will be sent.
