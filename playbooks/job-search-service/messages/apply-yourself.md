---
id: apply-yourself
title: Ready for you to send
channel: email
audience: client
purpose: Hands the approved papers and the link to the person, who sends the application themselves.
subject: "Ready to send: {{ job.title }} at {{ job.company }}"
approval: always
variables: [fields, params, job]
---
Hello {{ fields.name }},

The papers you said yes to are attached once more, and they are final. Please send the application yourself:

{{#if not empty(job.link)}}{{ job.link }}
{{else}}We have no link for this one. Look for {{ job.title }} on the careers page of {{ job.company }}.
{{/if}}
A few things that help:
- Check that the address in your browser is the employer's own site before you type anything.
- If the form asks something your papers do not answer, answer it truthfully or ask us.
- If anybody asks you for money to apply, stop, and tell us.

When you have sent it, tell us so in a reply, and we will keep track of it from there.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
