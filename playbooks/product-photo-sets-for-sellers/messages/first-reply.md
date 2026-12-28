---
id: first-reply
title: Reply to a seller's request about product photos
channel: email
audience: prospect
purpose: Answer a seller who asked about a variant photo set and offer a small pilot.
subject: One product photo set for {{ fields.business_name }}
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

Thank you for asking about product photos for {{ fields.business_name }}. We can start with one sellable variant and agree which angles, labels or included parts buyers need to see.

Please tell us which SKU and marketplace category you want to start with, and whether you already have full-resolution originals or a labelled sample for a studio shoot. We will confirm the rights, shot list and quote with you before work begins. You will review the exact exported files before final handoff.

Regards,
{{ params.desk_name }}

If you would rather not hear from us again, reply stop.
