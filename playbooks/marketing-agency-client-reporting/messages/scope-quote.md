---
id: scope-quote
title: Monthly report scope and fee
channel: email
audience: client
purpose: Confirm the review arrangement and quote one original client-month.
subject: Scope for the {{ fields.client_name }} monthly report
approval: always
variables: [fields, params]
---
Hello,

For each agreed month of {{ fields.client_name }}, we will reconcile the aggregate exports you can share, draft the report under {{ fields.agency_brand }}, and show your account lead which figures could not be confirmed. The authorized agency reviewer checks the exact draft and handles delivery through your usual channel.

The quoted fee per original client-month is {{ params.report_fee }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added.{{/if}} A correction to the same delivered report does not add a second fee.

Please confirm the sources, reporting timezone, deadline and reviewer before any data is supplied. If a source is delayed we can review a partial draft with you before handoff.

{{ params.desk_name }}
