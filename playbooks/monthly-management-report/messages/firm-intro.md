---
id: firm-intro
title: First note to an accountant or bookkeeper
channel: email
audience: prospect
purpose: One personal note to a CA firm or bookkeeper found on their own public page, saying what the desk prepares for a small business each month and asking only for an introduction if it would help a client of theirs.
subject: "A monthly report from your clients' trial balances"
approval: always
variables: [fields, params]
---
Hello {{ fields.name? }},

I came across {{ fields.firm }} through {{ fields.found_through }}. I run {{ params.business_name }} in {{ params.city }}. Each month we take a business's trial balance as the software exports it, check in code that it balances and agrees row by row, and send the owner one report: the month's profit and loss with last month beside it, the margins, the largest expenses, cash, what is owed to and by them, and how each bank ledger compares with the bank statement balance.

Every figure in the report names its row in the trial balance, and it says it is management information and unaudited. We do not keep books, audit, file returns or advise on tax, and we never log in to anyone's software.

If one of your clients would like to see their numbers each month without asking you for them, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send you. If you would rather not hear from us at all, reply "stop".
