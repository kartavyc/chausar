---
id: candidate-ad
title: Candidate-facing job ad
channel: document
audience: client
purpose: Present exact draft copy for the employer to review before distribution.
subject: "{{ post.role }}"
approval: always
variables: [post]
---
# {{ post.role }}

{{ post.employer }} is hiring for a {{ post.employment }} role in {{ post.location }}. Work arrangement: {{ post.arrangement }}. Hours and shifts: {{ post.hours }}.

Gross pay: {{ money(post.pay_min) }} to {{ money(post.pay_max) }} per {{ post.period }}.
Benefits: {{ post.benefits }}.

## What you will do

{{#each post.duties}}- {{ item }}
{{/each}}
## What you will need

{{#each post.requirements}}- {{ item.need }}
{{/each}}
## How to apply

Apply through {{ post.apply_url }} before {{ date(post.deadline) }}.

## Screening questions

{{#each post.questions}}- {{ item.text }}
{{/each}}
## How your application is used

{{ post.data_note }}
