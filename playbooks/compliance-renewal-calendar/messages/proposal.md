---
id: proposal
title: "Proposal"
channel: email
audience: prospect
purpose: "What the desk would do for a business that described itself, what it will not do, and what it costs, at the owner's price."
subject: "What we would do with your renewal and filing dates"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.business_name }}. Here is what we would do.

1. You send us your list of registrations, licences and filings as a spreadsheet, one line for each, with the date printed on the certificate or the last acknowledgement. A sheet we cannot read in full is refused whole, with the row and the reason, and nothing from it is kept.
2. We read each date on the official page of the authority and record the page and the day we read it. A line we have not read stays marked "not yet checked", and we send no reminder on it as if the date were certain.
3. We send you the register, and the calendar starts when you have read it against your certificates and said it is right.
4. We remind you as each date comes within thirty, fourteen, seven and one day, naming the item, the authority, the date and the documents to get ready. A reminder goes only for a date we read on the authority's page in the last {{ params.recheck_days }} days. We write to you once a day at most, so when several dates need a reminder on the same day, the later ones reach you on the days after.
5. When an item is done you send us the acknowledgement number and the day, and we keep them. A repeating item then gets its next date, which we read again before it is reminded.
6. If a date passes and nothing has reached us, we tell you once, and your accountant too if you have allowed it.
7. On the first of each month you get one letter with the next ninety days, what has passed, and what is not yet checked.

We do not file, sign in to a portal, hold a password or give tax or legal advice, and we cannot say that a date will be met or a penalty avoided. We remind; you and your accountant act.

Price

{{ money(params.monthly_fee) }} a month.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} {{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

The first register is built from your list without charge, so you can read it against your certificates before you pay anything. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
