---
id: replacement-note
title: "Replacement rows, to the client"
channel: email
audience: client
purpose: "The covering letter for rows that replace rows the client reported, naming the new companies and any row still owed. The new rows are the attached spreadsheet."
subject: "Replacement rows for {{ fields.name }}"
approval: always
variables: [fields, params, client, new_rows, owed]
---
Hello {{ client.contact_name? }},

The rows that replace the ones you reported are attached as a spreadsheet, in the same columns as before. These are the new companies:
{{#if new_rows}}{{#each new_rows}}- {{ item.fields.company }}, {{ item.fields.city? }}: {{#if item.fields.contact_kind == 'role_email'}}a role address{{/if}}{{#if item.fields.contact_kind == 'named_email'}}a named person's business address{{/if}}{{#if item.fields.contact_kind == 'contact_form'}}a contact form{{/if}}{{#if item.fields.contact_kind == 'phone'}}a phone number{{/if}}{{#if item.fields.contact_kind == 'guessed_email'}}an address built from a pattern{{/if}}; found on {{ item.fields.source_url }} on {{ date(item.fields.found_on) }}; {{#if item.fields.verifier_status == 'valid'}}a verifier's report says it works{{else}}no verifier report{{/if}}.
{{/each}}{{else}}- None.
{{/if}}
Rows still owed to you:
{{#if owed}}{{#each owed}}- {{ item.fields.company }}.
{{/each}}{{else}}- None.
{{/if}}
Reply to this letter with a contact point exactly as it is in the sheet if a new row is wrong too.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
