---
id: monthly-evidence
title: Private profile activity and change report
channel: email
audience: client
purpose: Report one evidence-backed observation window and recommend a concrete next check.
subject: "{{ brief.period }} Google profile report for {{ brief.location }}"
approval: always
variables: [brief, params]
---
Hello,

This is the Google profile report for {{ brief.location }} ({{ brief.place }}), from {{ brief.start }} through {{ brief.end }} inclusive. The account's last recorded status is {{ brief.profile_status }}.

**Corrections**

{{ brief.corrections }}

**Performance**

Source: {{ brief.source }}. Coverage: {{ brief.coverage }}.

{{#each brief.metrics}}- {{ item.label }}: {{ item.current }}. {{ item.comparison }}
{{/each}}
{{ brief.comparison_note }} Call clicks, direction requests and website clicks are interactions. They do not count completed calls, visits or sales and cannot establish search placement or why the figures changed.

**Next check**

{{ brief.next }}

Please reply with the date and evidence reference if a public detail has changed since this report.

{{ params.desk_name }}
