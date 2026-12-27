---
id: listings-refused
title: Your listing sheet could not be read
channel: email
audience: client
purpose: Tells a broker which rows of their listing sheet did not fit and why. Nothing from the sheet was kept.
subject: "Your listing sheet {{ filename }}: some rows need a change"
approval: always
variables: [fields, params, filename, reasons]
---
Hello {{ fields.contact_name? }},

We could not read {{ filename }} as it is, so nothing from it was used. Here is what needs a change:

{{#each reasons}}- {{ item }}
{{/each}}
Please change the sheet as listed and send the whole of it again. The rows that were fine are read again with it, so nothing is lost.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
