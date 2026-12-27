---
id: have-a-look
title: The walkthrough to look at
channel: email
audience: client
purpose: Sends a version that passed its checks for the client to look at, with what changed, and says how corrections and the final version work.
subject: "{{ fields.ref }}: your walkthrough to look at (version {{ version }})"
approval: always
variables: [fields, params, version, zip_name, changes, again, client]
---
Hello {{ client.contact_name? }},

The walkthrough of {{ fields.configuration? }} in {{ fields.locality }} is attached as {{ zip_name }}. Unzip it and open the home's page in any browser: the button on it starts the walk at the first room. It works on a phone and without a connection.

What is in this version:
{{#each changes}}- {{ item }}
{{/each}}
{{#if again == 'shown'}}This is the corrected version. If it is right, just say so and it is yours.{{else}}Please walk through it as a buyer would. If a photo should be taken again, a way between rooms sits in the wrong place or a name is wrong, tell us room by room: one round of changes is included. If it is right as it is, say so and this version is yours.{{/if}}

Regards,
{{ params.owner_name }}
{{ params.business_name }}
