---
id: seller-intro
title: First note to a seller a practitioner introduced
channel: email
audience: prospect
purpose: The first note to a seller after their practitioner introduced them. Ask the owner before sending.
subject: "{{ referred_by.firm }} suggested we write about your marketplace payouts"
approval: always
variables: [fields, params, referred_by]
---
Hello {{ fields.contact_name? }},

{{ referred_by.name? }} at {{ referred_by.firm }} suggested I write to you. I run {{ params.business_name }}, a small desk in {{ params.city }} that checks marketplace payouts for sellers like {{ fields.business_name }}.

Each month you export the settlement, orders and payout reports from your seller account and your bank statement, and we match every order to its payout and its bank credit. You get one report: what was paid, what was underpaid or charged above your own fee card, and what each of your products earns after fees, returns and advertising. Every figure points to the rows behind it, and we never ask for your login.

If that would help, reply with roughly how many orders you get in a month, which marketplaces you sell on, and whether you can export the reports yourself. If your sales are mixed with cash sales in the same books, or you need someone to file your returns, we are not the right desk.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop" and we will not write again.
