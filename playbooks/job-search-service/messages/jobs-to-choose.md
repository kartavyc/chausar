---
id: jobs-to-choose
title: Jobs to choose from
channel: email
audience: client
purpose: A short list of open jobs with why each one fits and what the person may lack. They choose; nothing is prepared for a job they did not choose.
subject: "{{ len(jobs) }} {{#if len(jobs) == 1}}job{{else}}jobs{{/if}} for you to look at"
approval: always
variables: [fields, params, jobs]
---
Hello {{ fields.name }},

{{#each jobs}}{{ item.title }}, {{ item.company }}{{#if not empty(item.city)}}, {{ item.city }}{{/if}}
Why it may fit: {{ item.summary }}
{{#if len(item.gaps) > 0}}What you may lack, or what the advertisement does not say: {{#each item.gaps}}{{ item }} {{/each}}
{{/if}}{{#if not empty(item.url)}}Read it here: {{ item.url }}
{{/if}}
{{/each}}Please tell us which of them you want, by the name of the employer, and which you do not. A few words on why not help us to look better next time.

We prepare papers only for the ones you choose. Choosing none is fine too.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
