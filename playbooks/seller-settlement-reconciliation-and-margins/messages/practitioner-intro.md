---
id: practitioner-intro
title: First note to a GST practitioner
channel: email
audience: prospect
purpose: One personal note to a practitioner or CA firm found on their own public page, saying what the desk does with a seller's marketplace files and asking only for an introduction if it would help one of their clients.
subject: "A monthly settlement check for your marketplace sellers"
approval: always
variables: [fields, params]
---
Hello {{ fields.name? }},

I found {{ fields.firm }} through {{ fields.found_through }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that reads a marketplace seller's settlement, orders, payout and bank files each month and shows, row by row, which orders were paid, what was charged above the seller's own fee card, and what each product really earns.

You may know the pattern: a client sends a year of payout statements at filing time and nobody can say whether they add up. We do the matching in code from the files the seller exports, and every figure in the report points to the rows it came from. We do not file returns, give tax advice or log in to a seller's account.

If a client of yours would find that useful, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send you. If you would rather not hear from us at all, reply "stop".
