---
id: first-reply
title: Private reply about a possession walkthrough
channel: email
audience: prospect
purpose: Answer a buyer who asked about documenting a flat.
subject: "Your possession walkthrough for {{ fields.unit_label }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.via == 'introduction'}}We received your permission to write about the possession walkthrough for {{ fields.unit_label }}.{{else}}Thank you for asking about a possession walkthrough for {{ fields.unit_label }}.{{/if}}

We can turn your collector's dated notes and photos into a room-by-room list you can use to discuss repairs and keep track of what was rechecked.

Please tell us the date on the possession offer and who can arrange access to the flat. We can agree a private way to share documents and photos before you send them.

Regards,
{{ params.desk_name }}

If you'd prefer no further email, reply “stop”.
