---
id: file-refused
title: A file that could not be read
channel: email
audience: client
purpose: Tells a client that a file was not read, which file and exactly why, so they can send it again. Nothing from a file that was not read is kept.
subject: "We could not read {{ filename }}"
approval: always
variables: [fields, params, client, filename, kind_words, reasons]
---
Hello {{ client.contact_name? }},

We could not read {{ filename }}, which you sent as your {{ kind_words }} for {{ month(fields.month) }}. Nothing from it was kept, and nothing has been checked against it.

{{#each reasons}}- {{ item }}
{{/each}}
Please download it again and send it as it comes from your software or the portal, without changing it. A file is read whole or not at all, because a few rows left out would make every total wrong without anyone seeing it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
