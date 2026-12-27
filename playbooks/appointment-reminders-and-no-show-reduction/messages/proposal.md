---
id: proposal
title: Proposal to a practice
channel: email
audience: client
purpose: What we would do for a practice that fits, and what it costs.
subject: "How we would remind your clients"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.name }}. You take about {{ fields.weekly_appointments }} appointments a week, and you think about {{ fields.baseline_no_show_pct }} percent of clients do not come. Here is what we would do.

1. You send us your diary of the last eight weeks, so we can measure your no-show rate before we start, and your upcoming bookings with each client's phone number and whether they agreed to reminders.
2. Two hours before each appointment, the client gets a short reminder from your own WhatsApp number with the day and the time, and nothing about their treatment. You approve each one before it goes. If you move or cancel the appointment on your diary after that, the reminder does not go. WhatsApp lets a business start a conversation only with wording it has approved, so we send you the reminder's wording and you submit it once from your WhatsApp Business account before we start.
3. We read the answers. A confirmation is noted on your diary; a cancellation comes to you the same day so you can offer the slot to someone else.
4. Each week you get one page: appointments held, cancelled and missed, and your no-show rate next to the rate before we started.

We never write to anyone who did not book with you, never send offers, and never book or move appointments ourselves.

Price

{{ money(params.monthly_fee) }} a month.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

{{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
