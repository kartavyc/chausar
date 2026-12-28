---
id: care-offer
title: One commissioned month of website care
channel: document
audience: client
purpose: Agree a fee, included edit time and exclusions before beginning care.
subject: "Care plan for {{ fields.host_key }}"
approval: always
variables: [fields, params]
---
Hello,

Here is the proposed scope for {{ fields.host_key }}. For one commissioned calendar month we review backup and restore evidence, the agreed public checks, certificate and domain dates, one designated form and the agreed pages. The month includes {{ params.edit_minutes }} minutes of small content edits. Each production change needs your approval for the exact change, window and rollback. You keep control of production and hosting.

The fixed fee is {{ money(params.monthly_fee) }} for that month. We bill once the report has been handed over and the handoff calendar month has closed.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} Payment is due {{ params.due_days }} days from invoice issue. We agree each term in writing and discuss a new quote before doing any extra work.

Hosting and licence purchases, new pages or functionality, migrations, redesigns, checkout changes, emergency cleanup and forensic investigation are outside this scope. The report records observations from the agreed checks. Please reply with the person authorized to approve changes and receive the report.

{{ params.desk_name }}
