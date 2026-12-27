---
id: words-for-approval
title: The words for your site
channel: email
audience: client
purpose: The first words our writer drafted for a broker's site, for the broker to read before the owner approves them on the Websites screen.
subject: "The words for your new site, for you to read"
approval: always
variables: [fields, params, headline, intro, about, held]
---
Hello {{ fields.contact_name? }},

Here are the words we would put on your site. Please read them as a buyer would. Reply "yes" if they are right, or tell us what to change; nothing goes on the site until you have.

The headline on your home page:
{{ headline }}

Under it:
{{ intro }}

About your firm:
{{ about }}

{{#if held == 1}}One of your listings needs a RERA registration and has none in your sheet, so it is held back from the site. Send us its number and it will be added.
{{/if}}{{#if held > 1}}{{ held }} of your listings need a RERA registration and have none in your sheet, so they are held back from the site. Send us their numbers and they will be added.
{{/if}}The Hindi words say the same; ask us for them if you would like someone to read them too.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
