---
id: handover
title: Your site, handed over
channel: email
audience: client
purpose: Tells a broker that a version of their site passed every check and is ready for their web person, with where to find it, what was checked and what changed.
subject: "Your site, version {{ version }}, ready to upload"
approval: always
variables: [fields, params, version, folder, zip_name, changes, warnings, compare]
---
Hello {{ fields.contact_name? }},

Version {{ version }} of your site passed every check and is ready. It is attached as {{ zip_name }}, and kept with us in the folder {{ folder }}. Inside are the site's files and a page of instructions for whoever looks after your web space: they upload what is in the site folder and nothing else.

What changed:
{{#each changes}}- {{ item }}
{{/each}}
{{#if warnings}}Worth knowing, though none of these stopped the handover:
{{#each warnings}}- {{ item }}
{{/each}}
{{/if}}{{#if compare}}Your present site and the new one, measured the same way from their files:
{{#each compare}}- {{ item.label }}: {{ item.before }} before, {{ item.after }} now
{{/each}}
{{/if}}Enquiries from the form reach us while our office computer is running and come to you the same day; the call and WhatsApp buttons work at all times.

What an advertisement must show is for you and your advocate to decide; the site shows what your records say. Reply with any change, and we will rebuild and hand it over again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
