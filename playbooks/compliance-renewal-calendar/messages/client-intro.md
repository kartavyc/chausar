---
id: client-intro
title: "First note to a client an accountant introduced"
channel: email
audience: prospect
purpose: "The first note to a business owner after their accountant introduced them. Ask the owner before sending."
subject: "{{ referred_by.firm }} suggested we write about your renewal dates"
approval: always
variables: [fields, params, referred_by]
---
Hello {{ fields.contact_name? }},

{{ referred_by.name? }} at {{ referred_by.firm }} suggested I write to you. I run {{ params.business_name }}, a small desk in {{ params.city }} that keeps the renewal and filing dates of small businesses like {{ fields.business_name }}.

You send us a list of what you hold: your registrations, licences and filings, with the date printed on each certificate. We read each date on the authority's own page, send you back a register to read against your certificates, and then remind you as each date comes within thirty, fourteen, seven and one day, saying what to get ready, never more than one message a day. You send us the acknowledgement when it is done and we keep it. On the first of each month you get everything in one letter.

If that would help, reply with what kind of business you run, how many people work in it, which registrations you hold, and whether you have the certificates and the last acknowledgements at hand. We do not file, we never ask for a login, and we cannot say what a penalty would be; your accountant does that.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop" and we will not write again.
