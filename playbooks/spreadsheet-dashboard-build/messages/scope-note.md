---
id: scope-note
title: Proposed dashboard scope
channel: email
audience: client
purpose: Confirm the workbook scope before asking for protected data.
subject: Sales workbook scope for {{ fields.business_name }}
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

The build covers one INR sales export and three consecutive closed calendar months. The fee is {{ money(params.build_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

Before sharing any files, please identify who controls the export, the person allowed to receive the workbook, and who will run the next refresh. We will agree how your system dates sales and returns and which separate monthly report supplies the counts and amounts we check against. I will send you the exact columns after those decisions are recorded.

I will show where the two sources disagree before preparing a workbook. At handover we will pick a category together, compare its figures across the three months and run through the next refresh from a fresh export. Hosting and ongoing refresh work are outside this build fee.

{{ params.desk_name }}
