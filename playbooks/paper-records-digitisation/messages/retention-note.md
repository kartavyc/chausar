---
id: retention-note
title: Observed custody and copy inventory
channel: document
audience: client
purpose: Describe observed custody and explicit digital copy statuses from the reviewed evidence.
subject: "Custody and copy review for {{ inventory.revision }}"
approval: always
variables: [inventory, params]
---
Copy review for {{ inventory.revision }} on {{ inventory.checked_on }} by {{ inventory.checked_by }}. The agreed schedule reference is {{ inventory.schedule_ref }}.

Physical originals: {{#if inventory.originals.status == 'returned'}}signed return verified{{else}}{{#if inventory.originals.status == 'desk_held'}}held by the desk pending handback{{else}}remain with the client's custodian{{/if}}{{/if}}. Holder {{ inventory.originals.custodian }}. Location {{ inventory.originals.location }}. Evidence {{ inventory.originals.evidence_ref }}, observed on {{ inventory.originals.observed_on }}.

{{#each inventory.copies}}- {{ item.label }} at {{ item.location }}, holder {{ item.custodian }}. {{#if item.status == 'restricted'}}Restricted copy retained{{else}}{{#if item.status == 'client_control'}}Under client control{{else}}{{#if item.status == 'backup_pending'}}Backup follow-up pending{{else}}{{#if item.status == 'none_observed'}}No copy observed in this location{{else}}Disposition independently evidenced{{/if}}{{/if}}{{/if}}{{/if}}. Evidence {{ item.evidence_ref }}.{{#if item.sha256}} SHA-256 {{ item.sha256 }}.{{/if}}{{#if item.review_on}} Review on {{ item.review_on }}.{{/if}}{{#if item.reason}} Detail {{ item.reason }}.{{/if}}
{{/each}}
Pending backup or originals follow-ups: {{ inventory.pending }}.{{#if inventory.next_review}} The earliest review date for a restricted copy or pending location is {{ inventory.next_review }}.{{/if}}

{{ params.trading_name }}
