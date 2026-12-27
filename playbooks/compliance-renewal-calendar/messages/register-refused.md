---
id: register-refused
title: "A list that does not fit"
channel: email
audience: client
purpose: "Tells a client that their sheet was refused whole, which rows or columns were the reason, and what to send, so they can send it again. Nothing from a refused sheet is kept."
subject: "We could not read {{ filename }}"
approval: always
variables: [fields, params, filename, reasons]
---
Hello {{ fields.contact_name? }},

We could not read {{ filename }}, which we took to be your list of registrations, licences and filings. Nothing from it was kept, and no date has been put in your calendar from it.

{{#each reasons}}- {{ item }}
{{/each}}
Please correct it and send it again. A sheet that is nearly right is still refused whole, because a missing line would be a date nobody reminds you of, without anyone seeing it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
