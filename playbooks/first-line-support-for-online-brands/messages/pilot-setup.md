---
id: pilot-setup
title: What we need for the queue pilot
channel: document
audience: client
purpose: Give the brand owner the onboarding checklist after the scope call.
subject: Set up your email support pilot
approval: always
variables: [fields, params]
---
Hello,

To start the {{ fields.brand_name }} pilot, please name the person who handles refunds, disputes and urgent complaints, as well as their backup. Give us the current shipping and returns policy revision and a read-only way to look up orders. Please send instructions for assigning a scoped seat through your admin console rather than sending credentials by email.

We will review the agreed email queue against a scrubbed sample first. Please confirm the monthly ticket capacity, first-reply target in elapsed hours, staffed hours and processing terms before opening the live mailbox to the desk.

The monthly fee in the proposal is {{ params.monthly_fee }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} {{#if params.part_months == 'by_days'}}We charge the first and last months for the share of the days you are with us.{{else}}We charge the full fee for the first and last months.{{/if}}

Please use your usual secure channel for permissions and approved policy documents.
