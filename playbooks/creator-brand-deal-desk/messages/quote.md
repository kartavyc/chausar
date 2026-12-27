---
id: quote
title: Creator-approved quote draft
channel: document
audience: owner
purpose: Give the creator a sponsor-facing quote to review against the current brief.
approval: never
variables: [fields, quote]
---
# Proposed scope for {{ fields.campaign }}

For {{ fields.brand_name }}

- Production and delivery: {{ fields.scope_summary }}.
- Campaign dates: {{ fields.work_from }} to {{ fields.work_until }}.
- Placement: {{ quote.rights }}.
- Exclusivity: {{ quote.exclusivity }}.
- Included revision rounds per deliverable: {{ fields.revision_cap }}.
- Production {{ fields.base_fee }}, usage {{ fields.rights_fee }}, exclusivity {{ fields.exclusivity_fee }}. Total fees before any applicable tax {{ money(quote.total) }}.

This is a proposal for the scope above. Please confirm who approves the drafts and which legal entity and purchase order finance will use. We will agree disclosure, payment terms and any additional work in writing before production begins.
