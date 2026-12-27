---
id: referrer-intro
title: "First note to an accountant"
channel: email
audience: prospect
purpose: "One personal note to a chartered accountant or company secretary found on their own public page, saying what the desk does for a small business's dates and asking only for an introduction if it would help one of their clients."
subject: "Dates your small-business clients can miss"
approval: always
variables: [fields, params]
---
Hello {{ fields.name? }},

I found {{ fields.firm }} through {{ fields.found_through }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that keeps a register of the licences, renewals and filing dates of a small business, reads each date on the authority's own page, and reminds the owner as it comes near, with the document to get ready.

You file what clients ask you to file, and still a licence ends or a form slips past, and it reaches you as an emergency. Our reminders go to the owner, and a date that has passed with nothing on file goes to you as well, if the client allows it. We do not file returns, give tax or legal advice, or hold anyone's login.

If a client of yours could use that, introduce us and I will write to them once, nothing more. No referral fee is paid or asked for either way.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

You will not get a second note from us. If you would prefer to hear nothing at all, reply "stop".
