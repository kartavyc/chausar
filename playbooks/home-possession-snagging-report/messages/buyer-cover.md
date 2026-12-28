---
id: buyer-cover
title: Buyer cover note for a repair discussion
channel: letter
audience: client
purpose: Let the buyer ask for a written repair response to a private report revision.
subject: "Walkthrough observations for {{ fields.unit_label }}"
approval: always
variables: [fields, handoff]
---
Hello,

I am sharing the agreed excerpts of the walkthrough report for {{ fields.unit_label }}, revision {{ handoff.revision }}, following the visit on {{ handoff.visit_day }}. My possession offer is dated {{ date(fields.possession_on) }}.

Could you confirm receipt and tell me, by issue ID, which items you will review, who will handle them, and when I can ask for a recheck? Please keep any items marked for qualified review and any access limits visible while we discuss the remaining items.

Thank you.
