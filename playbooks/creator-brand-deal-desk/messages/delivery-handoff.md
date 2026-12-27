---
id: delivery-handoff
title: Private accepted-work handoff
channel: document
audience: owner
purpose: Tie each schedule item to delivery and acceptance evidence before the creator checks the billing trigger.
approval: never
variables: [fields, handoff]
---
# Delivery handoff for {{ fields.campaign }}

{{ handoff.reason }}

Agreement reference: {{#if fields.signed_ref}}{{ fields.signed_ref }}{{else}}No signed reference recorded{{/if}}.

{{#each handoff.items}}- Item {{ item.slot }}, {{ item.asset }}. Version {{ item.version }}. Due {{ date(item.due) }}, delivered {{ date(item.delivered) }}. Proof {{ item.proof }}. Acceptance {{ item.acceptance }}.{{#if item.late}} Delivered after the agreed date.{{/if}}
{{/each}}
Check the condition that allows the creator to invoice in the signed terms. Confirm the billed entity and PO or written waiver using the creator's known sponsor contact.
