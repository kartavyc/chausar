---
id: result-ledger
title: Marketplace SKU evidence register
channel: document
audience: client
purpose: Explain which offers matched and direct the seller to the next action for exceptions.
subject: "Listing results for {{ fields.batch_name }}"
approval: always
variables: [fields, basis, ledger, live, open]
---
# Marketplace listing results

| Batch reference | Recorded value |
| --- | --- |
| Marketplace and account | {{ basis.marketplace }} / {{ basis.account }} |
| Category and template | {{ basis.category }} / {{ basis.template }} |
| Upload fingerprint | {{ basis.sha256 }} |
| Seller upload ticket | {{ ledger.ticket }} |
| Submitted | {{ ledger.submitted_at }} |
| Evidence report and time | {{ ledger.report_ref }} / {{ ledger.observed_at }} |
| Observed active and matching | {{ live }} |
| Awaiting a match or correction | {{ open }} |

## SKU register

{{#each ledger.rows}}
### {{ item.sku }} · {{ item.status }}

- Marketplace listing ID: {{#if item.listing_id}}{{ item.listing_id }}{{else}}Still to be confirmed{{/if}}
{{#if item.url}}- Storefront: {{ item.url }}
{{/if}}- Evidence: {{#if item.evidence}}{{ item.evidence }}{{else}}Check the seller report and ticket above{{/if}}
- Finding: {{ item.reason }}
{{/each}}

An active match refers to the dated seller status and storefront evidence for that offer. The marketplace can change its status afterward. Use the original ticket to track pending results. For a rejected, suppressed or mismatched offer, verify the current identifier and reason in the seller portal before preparing a corrected file for separate review. When a SKU is missing from the evidence, bring back a new capture for that SKU and the rest of the batch.
