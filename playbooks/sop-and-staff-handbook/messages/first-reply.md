---
id: first-reply
title: Reply to a requested handbook conversation
channel: email
audience: prospect
purpose: Confirm the recipient's request for one conversation about SOPs and a staff handbook.
subject: "Your SOP and handbook inquiry for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.route == 'permitted_referral'}}An adviser introduced us with your permission to reply about your staff handbook.{{else}}Thank you for asking about SOPs and a staff handbook.{{/if}}

What is the first routine a new shift lead has to learn, and who can show us how it works on a normal shift? It also helps to know which branch is in scope and who can confirm the current handbook wording.

Please keep policy papers and staff information out of this thread. We can agree a private way to review the material after the scope call.

Regards,
{{ params.desk_name }}

If you would prefer no further contact, reply “stop”.
