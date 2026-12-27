---
id: pilot-proposal
title: Scope and fee for one issue
channel: email
audience: client
purpose: Give a qualified prospect the terms the owner can agree for a first issue.
subject: "One newsletter edition for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

For your first issue, we'll agree a calendar slot and the one action you want readers to take. We'll write three subject options and one edition from your checked facts, collect a single set of changes and ask you to approve the finished copy.

We'll compare your intended audience with the current consent and suppression evidence, then check the test build with you. Your team controls the final send from your own email platform. Once it is sent, we'll review the platform figures after two days and after seven days and share what to try next.

The fee for the sent edition is {{ money(params.edition_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} Your email platform is billed separately by your provider. We agree any extra work before doing it.

If this fits, tell me who can approve the edition and who manages opt-outs in your email platform. Please reply stop if you would rather close the enquiry.

{{ params.owner_name }}
{{ params.desk_name }}
