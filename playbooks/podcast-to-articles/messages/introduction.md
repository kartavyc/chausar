---
id: introduction
title: Introduction to the producer
channel: email
audience: prospect
purpose: An invited introduction about one named episode.
subject: "Written copy for {{ fields.show_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.buyer_name }},

I’m writing after {{ fields.lead_source }}. You mentioned {{ fields.recent_gap }}.

I turn a cleared episode transcript into an article and show notes. Each pull quote comes with its speaker and a time range, so your editor can hear it in context before using it.

If a paid pilot for one English episode would help, reply with the episode you have in mind and who reviews the copy. I’ll follow your lead on whether to continue.

{{ params.editor_name }}
{{ params.studio_name }}

If you would prefer no further contact, reply “stop”.
