---
id: proposal
title: Broker pilot proposal
channel: document
audience: client
purpose: Confirm the one-diary pilot and fee in response to a broker request.
subject: Viewing coordination for {{ fields.label }}
approval: always
variables: [fields, params]
---
# Viewing coordination pilot for {{ fields.label }}

{{ params.desk_name }} will set up one shared working diary for agreed listings and review inbound viewing requests from the routes you authorise. We compare the enquirer’s stated area, transaction type, budget ceiling and timing against verified property facts. When an answer is ambiguous, we record what needs clarifying. We handle access arrangements separately from property matching.

You choose the host and keep their calendar current. A viewing is recorded as booked after the enquirer selects the exact time and you verify the host can attend and the property is accessible. Each email is reviewed and leaves from your connected mailbox. We ask the host to record what happened so the private handover can distinguish attendance, cancellations and visits still awaiting review.

The fee for the accepted handover is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

Please reply with the diary owner, scope of listings, approved inbox and the authorised person who can accept the handover. We can agree the reporting dates and contact permissions before the first enquiry is entered.
