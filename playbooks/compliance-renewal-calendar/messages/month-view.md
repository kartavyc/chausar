---
id: month-view
title: "The month's letter"
channel: email
audience: client
purpose: "One letter on the first of the month with everything in the register, the next ninety days first, what has passed, what is not yet checked and what is later, each item named with its date."
subject: "{{ fields.business_name }}: your dates, {{ month(month) }}"
approval: always
variables: [fields, params, month, coming, passed, unchecked, reread, later, today]
---
Hello {{ fields.contact_name }},

This is the register we keep for {{ fields.business_name }} as it stands on {{ date(today) }}. It lists every item we hold for you, grouped by what you may need to do about it.

Next ninety days

{{#if len(coming) == 0}}Nothing is due in the next ninety days.
{{else}}{{#each coming}}- {{ date(item.due_on) }}: {{ item.what }} ({{ item.authority }}). Get ready: {{ item.documents_needed }}{{#if item.ask_ca}} To confirm with your accountant.{{/if}}
{{/each}}{{/if}}
Passed with no acknowledgement

{{#if len(passed) == 0}}Nothing.
{{else}}{{#each passed}}- {{ date(item.due_on) }}: {{ item.what }} ({{ item.authority }}). Reply with its acknowledgement number and the day if it was done.
{{/each}}{{/if}}
Not yet checked, so we send no reminder on them

{{#if len(unchecked) == 0}}Nothing; every item has had its date read on an official page.
{{else}}{{#each unchecked}}- {{ item.what }} ({{ item.authority }}), the date we hold is {{ date(item.due_on) }}, not yet read on an official page.
{{/each}}{{/if}}
{{#if len(reread) > 0}}Dates to be read again, and so not reminded until they are

{{#each reread}}- {{ date(item.due_on) }}: {{ item.what }} ({{ item.authority }}), last read on {{ date(item.read_on) }}.
{{/each}}
{{/if}}Later

{{#if len(later) == 0}}Nothing after the next ninety days.
{{else}}{{#each later}}- {{ date(item.due_on) }}: {{ item.what }} ({{ item.authority }})
{{/each}}{{/if}}
If a certificate you hold is not here, send it and we will add it. If a date here is not what your certificate says, tell us before it comes near.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
