---
id: confirm-contacts
title: The imported list, for the client to confirm
channel: email
audience: client
purpose: After the import, the client sees every invoice as we hold it and says whose contacts we may write to. Nothing is sent to their customers before this.
subject: "Your invoice list as we have it: please confirm"
approval: always
variables: [fields, params, invoices]
---
Hello {{ fields.contact_name? }},

We have imported your list. Here is each invoice as we hold it:

{{#each invoices}}{{#if empty(item.fields.duplicate_of)}}- {{ item.fields.number }}, {{ item.fields.debtor_name }}: {{ money(item.fields.outstanding) }} still owed, due {{ date(item.fields.due_on) }}. {{#if empty(item.fields.debtor_email)}}No contact email in your list, so we cannot remind until you send one.{{else}}Contact: {{ item.fields.debtor_contact? }}, {{ item.fields.debtor_email }}.{{/if}}{{#if not item.fields.delivery_proof}} No delivery proof on file, so we will not remind until you have it.{{/if}}{{#if not item.fields.debtor_is_business}} The customer is an individual, so we will not remind.{{/if}}
{{/if}}{{/each}}{{#each invoices}}{{#if not empty(item.fields.duplicate_of)}}
{{ item.fields.number }} appears more than once in your list. We have kept it once.
{{/if}}{{/each}}
Please reply with the invoice numbers whose contacts we may write to. We will write to no one else.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
