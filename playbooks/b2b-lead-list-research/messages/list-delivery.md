---
id: list-delivery
title: "The finished list, to the client"
channel: email
audience: client
purpose: "The covering letter for a delivered list: which companies are in it, which have no published contact point, which were left out and why, and what to do if a row is wrong. The list itself is the attached spreadsheet; no contact point is written in the letter."
subject: "Your list is ready: {{ fields.name }}"
approval: always
variables: [fields, params, client, with_contact, no_contact, left_out, stale, sampled]
---
Hello {{ client.contact_name? }},

Your list for {{ fields.name }} is attached as a spreadsheet. Here is how it stands against what we agreed.

Rows agreed: {{ fields.target_rows }}
Rows on this list with a contact point: {{ len(with_contact) }}
Companies that fit and publish no contact point: {{ len(no_contact) }}
{{#if stale}}Companies set aside because the page we read is too old to rely on: {{ len(stale) }}
{{/if}}{{#if len(with_contact) < fields.target_rows}}
This is all the search found. {{ fields.target_rows - len(with_contact) }} of the rows we agreed are not on it, and we are not looking any further unless you ask us to. If you want us to search again, reply and say so, and we will search again and send what we find as a further list.
{{/if}}{{#if stale}}
The companies set aside for an old page are named below. They are not on the list and are not charged. If you want them, reply and say so: we will read their pages again and send those that pass.
{{/if}}
Each row has the company, the contact point it publishes, what kind of contact point it is, the page it was found on, the date, why it fits, and what a verifier's report said about the address.
{{#if sampled}}
Before it was sent, a person at our desk looked at the rows of these companies, with the pages they came from:
{{#each sampled}}- {{ item.fields.company }}
{{/each}}{{/if}}
Companies on the list with a contact point:
{{#if with_contact}}{{#each with_contact}}- {{ item.fields.company }}, {{ item.fields.city? }}: {{#if item.fields.contact_kind == 'role_email'}}a role address{{/if}}{{#if item.fields.contact_kind == 'named_email'}}a named person's business address{{/if}}{{#if item.fields.contact_kind == 'contact_form'}}a contact form{{/if}}{{#if item.fields.contact_kind == 'phone'}}a phone number{{/if}}{{#if item.fields.contact_kind == 'guessed_email'}}an address built from a pattern{{/if}}; found on {{ item.fields.source_url }} on {{ date(item.fields.found_on) }}; {{#if item.fields.verifier_status == 'valid'}}a verifier's report says it works{{else}}no verifier report{{/if}}.
{{/each}}{{else}}- None.
{{/if}}
Companies that fit and publish no contact point (nothing was guessed for them):
{{#if no_contact}}{{#each no_contact}}- {{ item.fields.company }}, {{ item.fields.city? }}; looked at on {{ date(item.fields.found_on) }} on {{ item.fields.source_url }}.
{{/each}}{{else}}- None.
{{/if}}
{{#if stale}}Companies set aside because the page we read is too old to rely on:
{{#each stale}}- {{ item.fields.company }}, {{ item.fields.city? }}; read on {{ date(item.fields.found_on) }} on {{ item.fields.source_url }}.
{{/each}}
{{/if}}Companies we looked at and left out:
{{#if left_out}}{{#each left_out}}- {{ item.fields.company }}: {{ item.fields.reject_reason? }}
{{/each}}{{else}}- None.
{{/if}}
Where a row says "no verifier report", no verifier has been run on that address. An address built from a pattern is in the list only where a verifier's report says it works.

If a row bounces or names the wrong person, reply with the contact point exactly as it is in the sheet and we will replace it, taking up to {{ params.replace_days }} days from your report. If anybody asks to be left alone, reply with their address and we will keep it on a suppression list and take the row off the list. Please send from your own address, with a way to opt out and your business address in every message.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
