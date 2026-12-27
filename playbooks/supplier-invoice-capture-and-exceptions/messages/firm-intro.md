---
id: firm-intro
title: First note to an accountant or bookkeeper
channel: email
audience: prospect
purpose: One personal note to a CA firm or bookkeeper found on their own public page, saying what the desk checks in a trader's supplier invoices each month and asking only for an introduction if it would help a client of theirs.
subject: "Supplier invoices checked against the GSTR-2B for your clients"
approval: always
variables: [fields, params]
---
Hello {{ fields.name? }},

I came across {{ fields.firm }} through {{ fields.found_through }}. I run {{ params.business_name }} in {{ params.city }}. Each month we take a trader's purchase register and their GSTR-2B as they download them, and check every supplier invoice in code: which ones the supplier has not filed, which ones are in the GSTR-2B but were never booked, lines keyed twice, GSTINs that do not check out and bills left unpaid for a long time.

The client gets one report in which every item names the row of their own file, so the list you work from before filing is already made. We do not file returns, decide on credit or give tax advice, and we never log in to the portal.

If one of your clients books a lot of purchase bills and would like that list each month, you are welcome to introduce us and I will write to them once. We neither pay nor ask for referral fees.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send you. If you would rather not hear from us at all, reply "stop".
