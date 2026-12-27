---
id: proposal
title: Proposal
channel: email
audience: prospect
purpose: What the desk would do for a prospect who told us about their overdue invoices, and what it costs, at the owner's prices.
subject: "How we would follow up your overdue invoices"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about your invoices. You have {{ fields.overdue_count }} overdue, the oldest {{ fields.oldest_days }} days past due{{#if fields.disputed_share_pct > 0}}, and you think about {{ fields.disputed_share_pct }} percent of the money is disputed{{/if}}. Here is what we would do.

1. You send us your list of unpaid invoices. We import it, set aside duplicates, invoices to individuals and any without delivery proof, and send the list back so you can tell us whose contacts we may write to.
2. Each confirmed invoice gets up to four reminders, from friendly to a last note, a week or more apart. Each one quotes what is still owed that day and leaves from your own mailbox, signed by the person you choose. You approve each one before it goes.
3. We read every reply the day it arrives. A promised date is recorded and reminders wait until it passes. A dispute stops the reminders and comes to you the same day.
4. You tell us about payments as they arrive. A part payment gets its own thank-you, and later reminders quote what is left.
5. Each week you get one page: what is still owed, what was paid and what was promised.

We do not send legal notices, phone your customers or write to anyone you have not confirmed.

Price

{{ money(params.monthly_fee) }} a month{{#if params.success_share > 0}}, plus {{ params.success_share }} percent of the money your customers pay on an invoice after our first reminder about it was sent. Money paid before then, and anything already paid when your list reaches us, is never counted. Each of our invoices lists the payments the share was worked out from{{/if}}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to our charges.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the monthly fee is charged only for the days we work for you. If you start on the 18th of a 31-day month, for example, you pay for 14 of its 31 days.{{else}}The monthly fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

We cannot tell you in advance how much will be paid; the weekly page shows it as it happens. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
