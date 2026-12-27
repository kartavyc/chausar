---
id: accountant-intro
title: First note to an accountant or CA firm
channel: email
audience: prospect
purpose: One personal note to an accountant found by the weekly search, offering to follow up overdue invoices for any of their clients who would like it. Sent once per firm, ever.
subject: "Overdue invoices among your clients in {{ params.city }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.name? }},

I found {{ fields.firm }} through {{ fields.found_through }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that follows up overdue invoices owed to small manufacturers and service firms by their business customers.

Your clients may know the pattern: invoices age month after month because nobody has time to write the reminders, record the part payments and keep track of what each customer said. We do that from the client's own mailbox, in their name, and the client approves every reminder before it goes. Each week they get one page showing what is still owed, what was paid and what was promised.

If one of your clients would find that useful, you are welcome to introduce us, and I will write to them once. We neither pay nor ask for referral fees.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send you. If you would rather not hear from us at all, reply "stop".
