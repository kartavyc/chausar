---
id: scope-offer
title: Fixed offer for the release round
channel: document
audience: client
purpose: Set the QA and billing boundaries before accepting a release.
subject: "Proposed QA round for {{ fields.app_label }}"
approval: always
variables: [fields, params]
---
Hello,

We propose one functional QA round for {{ fields.app_label }}. Before commissioning, we will agree the version and build for each platform, the device and OS pairs, and what each chosen flow needs to do. The tester will use your authorized staging or sandbox setup and synthetic accounts.

Your private report will show what passed, failed, was blocked or was not run. Findings will include the observed behavior, exact target and reviewed evidence references. One targeted fix check covers agreed failed pairs on named replacement builds.

The fixed fee is {{ money(params.round_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We review the invoice after you acknowledge the baseline report. If access prevents every functional observation, we hold the fee.

You decide whether to release. Store review, tester enrollment, live data and security assessments are outside this engagement. Please confirm the written scope and the private recipient before sending any artifacts.

Regards,
{{ params.desk_name }}
