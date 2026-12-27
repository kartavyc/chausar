---
id: proposal
title: Proposal
channel: email
audience: prospect
purpose: What the desk would build for a broker who described their business, and what it costs, at the owner's prices.
subject: "What we would build for {{ fields.firm }}, and what it costs"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.firm }}. You advertise about {{ fields.listings_count }} listings{{#if fields.agent_rera}} under your registration {{ fields.agent_rera }}{{/if}}. Here is what we would do.

1. You send your listing sheet as you keep it: one row for each property, with its project, configuration, carpet area, price, locality, status, possession and the project's RERA registration. A row we cannot read is sent back to you with the reason; nothing is retyped by hand.
2. We build your site from it in code, in English and Hindi, in a design you choose from four. A listing that needs a registration and has none is held back until you give us its number.
3. Our writer drafts the words for your home page and your story. You read every word, change what you want, and only approved words go on the site. Words that promise returns, or call a registration an approval, are refused by the checks.
4. Before anything is handed over, every page is checked: registrations shown, links, headings, how heavy each page is on a phone, the form and its consent. You see what we found side by side with your present site, measured the same way.
5. You get the site as a folder and a zip with instructions for whoever looks after your web space. We do not upload it or touch your domain.
6. Each enquiry from the form comes to you the same day, sorted hot, warm or cold from what the buyer chose. The form sends through our office computer, so while it is off a buyer cannot send the form; the call and WhatsApp buttons on every page still reach you directly.

Price

{{ money(params.build_fee) }} once, for building the site and handing over the first version that passes every check. Then {{ money(params.monthly_fee) }} a month for keeping it up to date: listing changes, a new handover after each change, and your enquiries passed on.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to both.{{/if}}

{{#if params.part_months == 'by_days'}}For the first and last month of the monthly care, you pay only for the days your site was live with us.{{else}}The monthly care is charged in full for the first and the last month, whatever the day.{{/if}}

What an advertisement must legally show is for you and your advocate to decide; we show what your records say. We cannot promise a number of enquiries. If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
