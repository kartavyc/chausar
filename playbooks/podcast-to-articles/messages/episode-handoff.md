---
id: episode-handoff
title: Private editorial package for producer review
channel: email
audience: client
purpose: Deliver the exact edition the editor reviewed, followed by a private evidence index.
subject: "{{ fields.episode_name }} | Editorial package {{ fields.review_round }}"
approval: always
variables: [fields, params, package, index, producer]
---
Hello {{ producer }},

Here is package {{ fields.review_round }} for {{ fields.episode_name }}, based on transcript revision {{ fields.source_revision }}. The article and release copy are first. Keep the source index that follows with your internal review materials.

{{ package }}

## Private evidence index

{{ index }}

Before publishing, confirm names, facts and any disclosure with your team. Please reply with “accept package {{ fields.review_round }}” if this edition is correct.{{#if fields.review_round == 1}} For the included correction, send one list with the relevant paragraph, quote or timestamp.{{else}} If anything still needs attention, point me to the paragraph, quote or timestamp so we can agree the next step.{{/if}} If a speaker withdraws permission, hold the copy and tell me which passage is affected.

{{ params.editor_name }}
{{ params.studio_name }}
