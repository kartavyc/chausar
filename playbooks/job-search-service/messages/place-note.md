---
id: place-note
title: Note to a community
channel: email
audience: prospect
purpose: One personal note to an alumni group, community or placement cell found by the weekly search, with the address of the form. Sent once, ever.
subject: "Members of {{ fields.name }} who are thinking of changing jobs"
approval: always
variables: [fields, params]
---
Hello {{ fields.person? }},

I came across {{ fields.name }} through {{ fields.found_through }}. I run {{ params.business_name }}. We help people who have a job look for the next one: we find openings that fit, prepare the papers for the ones they choose, and keep track of it all. They approve every word, and they send each application themselves.

Some of your members may be thinking of moving and have no evenings left to look. If you think so too, you could pass on our form: {{ params.form_link }}. It says what we keep and asks only what we need. Please do not send us a list of names; whoever is interested can come to us.

There is nothing to sign and nothing in it for you except, I hope, a few members in better jobs. I am glad to answer questions first.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send. If you would rather not hear from us again, reply "stop".
