---
id: file-refused
title: A file that does not fit
channel: email
audience: client
purpose: Tells a seller that a file was refused whole, which file, and exactly which columns or rows were the reason, so they can send it again. Nothing from a refused file is kept.
subject: "We could not read {{ filename }}"
approval: always
variables: [fields, params, filename, kind, reasons]
---
Hello {{ fields.contact_name? }},

We could not read {{ filename }}, which we took to be your {{ kind }} file. Nothing from it was kept, and no figure has been worked out from it.

{{#each reasons}}- {{ item }}
{{/each}}
Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
