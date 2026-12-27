---
id: report-ack
title: "Answer to a client's report about rows"
channel: email
audience: client
purpose: "What happened to the rows a client reported: which rows are owed a replacement, within how many days, and which were taken off the list at an opt-out and put on the suppression list."
subject: "Your report about {{ fields.name }}"
approval: always
variables: [fields, params, client, owed, gone]
---
Hello {{ client.contact_name? }},

Thank you for telling us. This is where the rows you reported stand.

Rows we owe you a replacement for, to arrive, taking up to {{ params.replace_days }} days from your report:
{{#if owed}}{{#each owed}}- {{ item.fields.company }}.
{{/each}}{{else}}- None.
{{/if}}
Rows taken off the list at a request to be left alone, and kept on the suppression list so that no later list of ours holds them:
{{#if gone}}{{#each gone}}- {{ item.fields.company }}.
{{/each}}{{else}}- None.
{{/if}}
If something you reported is not in either list, it did not match a delivered row; please send the contact point exactly as it is in the sheet.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
