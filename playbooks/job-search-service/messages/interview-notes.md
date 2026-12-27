---
id: interview-notes
title: Notes before an interview
channel: email
audience: client
purpose: Notes for one interview, made only from the job's own words and from facts the person confirmed.
subject: "Notes for your conversation with {{ talk.company }}"
approval: always
variables: [fields, params, talk, notes]
---
Hello {{ fields.name }},

These notes come from the advertisement and from your own profile, and from nowhere else.

{{#if len(notes.strengths) > 0}}What to bring up:
{{#each notes.strengths}}- {{ item.says }} They ask for this: "{{ item.posting_quote }}".
{{/each}}
{{/if}}{{#if len(notes.topics) > 0}}What is likely to come up: {{#each notes.topics}}{{ item }}. {{/each}}

{{/if}}{{#if len(notes.employer) > 0}}About them:
{{#each notes.employer}}- {{ item.text }} ({{ item.url }})
{{/each}}
{{/if}}Think of one real example for each point before you go. If you do not know something, say so; it is a better answer than a guess.

You do not have to tell them what you earn now.

Afterwards, tell us in a line or two how it went.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
