---
id: proposal
title: Pilot scope and price
channel: document
audience: client
purpose: Give the expert a fixed pilot offer before taking source materials.
subject: "Pilot scope for {{ fields.course_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.expert_name }},

For {{ fields.course_name }}, we propose one English module with one to three lessons. The package includes a learner guide with practice activities, a companion answer and scoring guide, and drafts for a learner welcome and course listing. The fee includes one consolidated correction round before acceptance.

The fixed fee is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We prepare the invoice after you accept the exact package, we confirm the private transfer, and the month of acceptance closes. Payment is due {{ params.terms_days }} days after the invoice date.

You supply the teaching material, written permission for any included third-party items, and an expert review of the teaching and answers. We prepare editable text. If you include an existing clip, you supply reviewed captions and test it in your private course space.

If this matches your plans, please reply to agree the scope and fee and name the person who can approve the content and the final handoff.

{{ params.desk_name }}
