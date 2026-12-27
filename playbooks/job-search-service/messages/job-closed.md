---
id: job-closed
title: A job has closed
channel: email
audience: client
purpose: Tells the person that a job they were shown or chose is no longer open.
subject: "No longer open: {{ job.company }}"
approval: always
variables: [fields, params, job]
---
Hello {{ fields.name }},

The job at {{ job.company }} is no longer on their page, so we have stopped work on it. Please do not spend time on that application.

We go on with the others, and the next list will have new ones.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
