---
id: document-returned
title: Documents sent back, with the reason for each
channel: email
audience: client
purpose: Tells the client which documents failed a check and why, so it can send a corrected one. Sent once for the documents that failed in one check, never twice for the same document.
subject: "Documents to send again for {{ fields.label }}"
approval: always
variables: [fields, params, client, docs]
---
Hello {{ client.fields.contact_name? }},

We checked the documents you sent for {{ fields.label }}, which closes on {{ date(fields.deadline) }}. These need to be sent again:
{{#each docs}}- {{ item.fields.label }}: {{ item.fields.reject_reason }}
{{/each}}
When you send the new file, please tell us again the name it is issued to, the day it expires and its size. We will check it the same way. The rest of the documents are not affected.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
