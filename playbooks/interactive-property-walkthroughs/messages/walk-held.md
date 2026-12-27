---
id: walk-held
title: What we still need before making it
channel: email
audience: client
purpose: "Tells the client why the walkthrough of a home is not being made yet, in words they can act on: a registration, a plain yes on photos and people, or a photo that belongs to another home."
subject: "{{ fields.ref }}: what we need before we make the walkthrough"
approval: always
variables: [fields, params, reasons, client]
---
Hello {{ client.contact_name? }},

We have not made the walkthrough of {{ fields.configuration? }} in {{ fields.locality }} yet:

{{#each reasons}}- {{ item }}
{{/each}}
These are not formalities on our side. A page that shows a home has to carry its registration, and photos of rooms people live in, or with faces and names in them, cannot go online without the people's yes. As soon as you reply, we carry on.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
