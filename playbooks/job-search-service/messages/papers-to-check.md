---
id: papers-to-check
title: Papers to check
channel: email
audience: client
purpose: Goes with the finished CV and letter for one job. Their yes covers exactly these files; if the papers change they are asked again.
subject: "Your papers for {{ job.title }} at {{ job.company }}"
approval: always
variables: [fields, params, job]
---
Hello {{ fields.name }},

Your papers for {{ job.title }} at {{ job.company }} are attached. Every line about you comes from the profile you said was right.

{{#if len(job.checklist) > 0}}Please have this ready, the form may ask for it:
{{#each job.checklist}}- {{ item }}
{{/each}}
{{/if}}Please read both. If you would be glad to be asked about every line, reply directly to this email with "yes". If something should change, tell us what.

They go nowhere until you say yes, and after that it is you who sends them.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
