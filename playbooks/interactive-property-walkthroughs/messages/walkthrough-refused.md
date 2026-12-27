---
id: walkthrough-refused
title: The room sheet needs a change
channel: email
audience: client
purpose: Tells the client which rows of the room sheet could not be used and why. None of the sheet was taken.
subject: "{{ listing }}: please change the room sheet"
approval: always
variables: [fields, params, listing, reasons, client]
---
Hello {{ client.contact_name? }},

We could not join the photos of {{ listing }} yet, because the room sheet does not fit in these places:

{{#each reasons}}- {{ item }}
{{/each}}
Nothing from this sheet was used. Please send it again with the changes, and any photo it names that was missing, in the same message.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
