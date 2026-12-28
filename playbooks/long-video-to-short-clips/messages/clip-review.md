---
id: clip-review
title: The producer's edition review
channel: email
audience: client
purpose: Name the exact edition and ask for consolidated feedback.
subject: "{{ fields.recording }} | clip pack v{{ fields.edition }}"
approval: always
variables: [fields, params, index, producer, approver]
---
Hello {{ producer }},

The attached index lists the clips ready for private review. Open the matching files through our agreed transfer route. {{#if producer == approver}}Please reply with one written decision naming this edition and the clip IDs.{{else}}Please ask {{ approver }} to give us one written decision naming this edition and the clip IDs.{{/if}} For changes, send one list with the clip ID, the time within that clip and what you want corrected. If the pack is shorter than agreed, please confirm the revised scope and quoted fee when you accept it.

{{ index }}

The posting copy is included for your own use. You decide if and when the clips go live.

Regards,
{{ params.coordinator }}
{{ params.studio }}
