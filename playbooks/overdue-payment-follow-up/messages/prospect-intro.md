---
id: prospect-intro
title: First note to a business an accountant introduced
channel: email
audience: prospect
purpose: The first note to a business, after their accountant introduced them. Ask the owner before sending.
subject: "{{ referred_by.firm }} suggested we write about overdue invoices"
approval: always
variables: [fields, params, referred_by]
---
Hello {{ fields.contact_name? }},

{{ referred_by.name? }} at {{ referred_by.firm }} suggested I write to you. I run {{ params.business_name }}, a small desk in {{ params.city }} that follows up overdue invoices for businesses like {{ fields.business_name }}.

If some of your customers are paying late, we can take the follow-up off your hands. Reminders go from your own mailbox, in your name, and you approve every one before it is sent. We read the replies, record promises and payments, and send you one page each week.

If that would help, reply with roughly how many invoices are overdue, how late the oldest one is, and whether any of them are disputed. Your customers should be businesses rather than individuals; we do not follow up individuals.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop" and we will not write again.
