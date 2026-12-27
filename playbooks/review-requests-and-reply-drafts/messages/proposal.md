---
id: proposal
title: "Proposal"
channel: email
audience: prospect
purpose: "What the desk would do for a business that described itself, what it will not do, and what it costs, at the owner's price."
subject: "What we would do with the reviews at {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.name }}. Here is what we would do.

1. You send us your visit list as a sheet, one row for each visit: the customer's name and email, the day, your bill or booking number, whether they agreed to be contacted after the visit, and whether they are staff or family. We read only those columns, and we tell you about any other column we left unread.
2. Each working morning we prepare a request for every customer on the list who really visited, agreed, is not staff or family, and visited within the last {{ params.ask_within_days }} days. The words are the same for everyone and ask for an honest review, good or bad. We read nothing about how a customer felt, because we never choose who to ask by it.
3. The requests leave from your own mailbox, after we have approved each one word for word. A customer who replies "stop" is never written to again.
4. You send us the reviews that arrive on your profile as a sheet. For each one, five stars or one, we draft a reply. Where a review names a health or private matter we draft only a plain thanks that confirms nothing, and ask you to write your own words.
5. You read the drafts, change them as you like and post them yourself. You tell us the day, and we keep it. We never sign in to your profile.
6. On the first of each month you get one letter: requests sent, customers not asked and why, reviews received by stars, and where each reply stands.

We cannot promise a number of reviews or a rating. We give no reward for a review and we write no review. The platform's policy forbids those, and we will decline if asked.

Price

{{ money(params.monthly_fee) }} a month.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} {{#if params.part_months == 'by_days'}}For the month you start and the month you leave, the fee is charged only for the days we work for you.{{else}}The fee is charged in full for the month you start and the month you leave, whatever the day.{{/if}}

Before you pay anything, we will draft replies to two of your real reviews so you can read the tone against your own. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
