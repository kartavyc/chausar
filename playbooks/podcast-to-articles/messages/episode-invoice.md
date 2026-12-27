---
id: episode-invoice
title: Cover note for one accepted episode invoice
channel: email
audience: client
purpose: Send the issued invoice for the producer's accepted package.
subject: "{{ params.studio_name }} invoice {{ invoice.fields.number }} for {{ fields.episode_name }}"
approval: always
variables: [fields, params, invoice, producer]
---
Hello {{ producer }},

Invoice {{ invoice.fields.number }} for the accepted editorial package for {{ fields.episode_name }} is attached as a PDF. It was issued on {{ date(invoice.fields.issue_date) }} and is due on {{ date(invoice.fields.due_date) }}.

Your episode charge
{{#each invoice.fields.lines}}{{ item.description }} · {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}GST: {{ money(invoice.fields.tax) }}.
{{else}}No GST was added.
{{/if}}Total due: {{ money(invoice.fields.total) }}.

Please include the invoice number when paying by the method agreed with us. If you need us to check any detail, reply with the invoice number and the episode identifier.

{{ params.editor_name }}
{{ params.studio_name }}
