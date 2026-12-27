---
id: terms-review
title: Private terms review
channel: document
audience: owner
purpose: Record exactly which terms were reviewed and whether the desk found a blocker.
approval: never
variables: [fields, review]
---
# Terms review for {{ fields.campaign }}

Decision: {{ review.decision }}

{{ review.reason }}

- Brief or terms revision: {{#if fields.terms_ref}}{{ fields.terms_ref }}{{else}}No revision recorded{{/if}}
- Signed agreement reference: {{#if fields.signed_ref}}{{ fields.signed_ref }}{{else}}No signed reference recorded{{/if}}
- Disclosure: {{#if fields.disclosure}}{{ fields.disclosure }}{{else}}No disclosure recorded{{/if}}
- Approval route: {{#if fields.approval_route}}{{ fields.approval_route }}{{else}}No approval route recorded{{/if}}
- Payment terms: {{#if fields.payment_terms}}{{ fields.payment_terms }}{{else}}No payment terms recorded{{/if}}

Keep this review internal. Check the contract against these records before signing or allowing production and review every material change again. For a flagged restriction, resolve it privately before making any commitment to the sponsor.
