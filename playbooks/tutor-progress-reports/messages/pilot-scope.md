---
id: pilot-scope
title: Quote for the reporting pilot
channel: document
audience: client
purpose: Give the centre coordinator the service boundary and agreed price for review.
subject: "Monthly report pilot for {{ fields.centre_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.coordinator }},

For the pilot, we’ll agree one subject, one calendar month and a list of reports with your educator. We’ll use your verified lesson register, observations and any assessment scores. Where assessments were given under different conditions, the report will explain why there’s no direct comparison.

The fee is {{ params.report_fee }} per original report your educator approves and your centre records as handed over.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} Held reports and corrections to a delivered edition carry no additional charge.

Please confirm who will approve the educator’s copy and how the centre verifies each private guardian destination. We’ll test the process with invented evidence first.

{{ params.desk_name }}
