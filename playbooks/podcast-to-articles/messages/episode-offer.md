---
id: episode-offer
title: Scope and price for one episode
channel: email
audience: client
purpose: Agree a priced pilot and collect the transcript and editorial brief.
subject: "One-episode editorial pilot for {{ fields.show_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.buyer_name }},

For one episode we’ll prepare an English article of 800 to 1,500 words, show notes with timestamps, five pull quotes, a title and description, and a short newsletter blurb. A private source index lets your reviewer find the supporting statements and quotes. The price is {{ money(params.episode_fee) }} for the accepted package, with one consolidated correction included.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

Please reply with the episode identifier, runtime and a private copy of the English transcript with segment times and speaker names. We also need the documented reuse permission for the host and guests, the name of your editorial approver, the intended reader, and an example of your house style. Flag any ads, off-record remarks, uncertain speech or claims that need specialist review. If the episode is sponsored, include the agreed disclosure for this package.

We’ll confirm a review date when the materials are complete. Your team will decide whether and where to publish. If the pilot works for you, confirm the scope and price in your reply.

{{ params.editor_name }}
{{ params.studio_name }}
