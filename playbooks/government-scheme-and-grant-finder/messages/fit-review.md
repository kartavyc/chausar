---
id: fit-review
title: Dated scheme fit review and document checklist
channel: document
audience: client
purpose: Show the evidence, uncertainty and handoff route for each matched funding round.
subject: "Scheme fit review for {{ fields.business_name }}"
approval: always
variables: [fields, screen]
---
# Scheme fit review for {{ fields.business_name }}

{{#if fields.practice}}Fictional example. All programmes, authorities and source observations below were invented for this exercise.

{{/if}}Reviewed as of {{ screen.as_of }} UTC (calendar date). Project described by the applicant: {{ fields.project }}. Screening facts: {{ screen.project_facts }}.

Evidence rows reviewed: {{ screen.observations }}. Distinct rounds: {{ screen.rounds }}. Repeated copies set aside: {{ screen.duplicates }}. The list shows {{ screen.next_count }} to discuss next, {{ screen.verify_count }} to verify first and {{ screen.aside_count }} to set aside. Each round appears once. Within the first group, earlier closing times appear first.
{{#each screen.rows}}
## {{ item.name }} ({{ item.key }})

{{ item.disposition }}. {{ item.reason }}

- **Window** {{ item.window }}
- **Evidence** {{ item.evidence }}
- **Benefit** {{ item.benefit }}
- **Documents** {{ item.documents }}
- **Next step** {{ item.handoff }}
{{/each}}
Before spending on documents or committing funds, check the current notice again with the issuer. Take this checklist and any unresolved questions to the role named above. The issuer or lender decides eligibility and funding. The applicant or designated lender files through the published route.
