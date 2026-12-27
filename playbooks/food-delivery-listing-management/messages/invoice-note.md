---
id: invoice-note
title: Cover note for a correction round invoice
channel: document
audience: client
purpose: Identify the work on the separate invoice issued through Money.
subject: "Invoice for {{ fields.round_name }}"
approval: always
variables: [fields]
---
# Invoice for {{ fields.round_name }}

This covers the accepted correction round for {{ fields.locality }} on {{#if fields.platform == 'swiggy'}}Swiggy{{else}}Zomato{{/if}}, storefront {{ fields.storefront_ref }}. The agreed scope is on file as {{ fields.scope_ref }} and the results handoff is recorded as {{ fields.close_ref }}.

Please use the number, total and due date on the issued invoice. If a row or fee is in question, tell us which one and quote the scope reference so we can compare it with the handoff.
