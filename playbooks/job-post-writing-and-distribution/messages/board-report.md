---
id: board-report
title: Distribution and closeout register
channel: document
audience: client
purpose: Share the checked destinations and employer-supplied outcomes for one vacancy revision.
subject: "Board register for {{ ledger.role }}"
approval: always
variables: [ledger]
---
# Board register for {{ ledger.role }}

Employer: {{ ledger.employer }}. Checked vacancy revision: {{ ledger.revision }}.
Closeout begins: {{ date(ledger.deadline) }}.

Approved destinations: {{ ledger.planned }}. Destinations ever verified live: {{ ledger.verified }}. Destinations still without closeout evidence: {{ ledger.open }}.

{{#each ledger.destinations}}- {{ item.label }} ({{ item.host }}) · {{ item.status }}. {{ item.public_note }} {{ item.detail }}
{{/each}}
## Applicant check-ins

Day three: {{ ledger.day3 }}
Day seven: {{ ledger.day7 }}

Applicant counts come from your team after its cross-board deduplication. Qualified means an applicant your team assessed as meeting every confirmed must-have. Please tell us if the reported audience or screening criteria changed.

## Closeout

{{ ledger.closeout }}
