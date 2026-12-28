---
id: client-report
title: Private home possession report
channel: document
audience: client
purpose: Show room coverage, the snag register and unresolved holds at this visit.
subject: "Possession report {{ result.revision }} for {{ result.unit }}"
approval: always
variables: [result, params]
---
# Home possession report

**{{ result.unit }}**

- Revision {{ result.revision }} · {{ result.visit_label }} · {{ result.visit_day }}
- Possession offer dated {{ result.possession_day }}

Prepared by {{ params.desk_name }} for the authorized buyer or representative.

This report documents visible observations and access limits from the visit. It makes no professional or legal determination. An unavailable room, fixture or utility has an unknown condition.

## Room coverage

**Agreed rooms** {{ result.rooms_total }} · **Observed** {{ result.rooms_seen }} · **Limited** {{ result.rooms_limited }} · **Unobserved** {{ result.rooms_unseen }}

{{ result.room_lines }}

## Snag register

**Distinct items** {{ result.issue_total }} · **Open** {{ result.open_count }} · **Reopened** {{ result.reopened_count }} · **Held for qualified review** {{ result.held_count }} · **Last recorded as fixed** {{ result.fixed_count }}

**Earlier items outside this visit's evidence** {{ result.not_rechecked }}. Where they appear below, their earlier status is shown for continuity.

{{ result.issue_lines }}

## Follow-up

Use the issue ID in any response or repair record. The evidence index identifies the source files, capture times and location views. Ask the desk to share copies through the agreed private channel. Potential hazards and uncertain observations stay with a qualified reviewer. The desk can refer you to someone in the relevant discipline.

A signed receipt identifies the revision you received. It records receipt of the report and the listed exceptions. The buyer makes any separate decision about accepting keys or agreeing repairs.

## Receipt for revision {{ result.revision }}

I acknowledge receipt of the report for {{ result.unit }}, revision {{ result.revision }}.

**Exceptions at receipt** {{ result.receipt_exceptions }}

- **Name** ______________________________
- **Role** Buyer / Authorized representative
- **Signature** __________________________
- **Date** _______________________________
