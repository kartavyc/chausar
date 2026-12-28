---
id: baseline-report
title: Private baseline coverage and defect report
channel: document
audience: client
purpose: Show exact functional coverage and evidence for the agreed baseline.
subject: "{{ qa.app }} functional QA | {{ qa.revision }}"
approval: always
variables: [qa, params]
---
# {{ qa.app }} functional QA report

Revision {{ qa.revision }} · scope {{ qa.scope }} (agreed {{ date(qa.approved_on) }}) · {{ qa.environment }} · {{ params.desk_name }}

## Agreed coverage

Agreed pairs: {{ qa.planned }}. Passed: {{ qa.passed }}. Failed: {{ qa.failed }}. Blocked: {{ qa.blocked }}. Not run: {{ qa.unrun }}.

A pair is one flow on one agreed device and build. Passed and failed are observed functional results. Blocked pairs stopped before a functional result could be observed. Not run means there is no run result for that pair.

{{#each qa.builds}}- {{ item.platform }} {{ item.version }}, build {{ item.build }}, artifact {{ item.artifact }}
{{/each}}
## Pair results

{{#each qa.cells}}- **{{ item.cell }} · {{ item.flow }} · {{ item.device }} · {{ item.status }}**
  Expected: {{ item.criterion }}
  {{ item.detail }}
{{/each}}
## Defect triage

Blocker stops a release-critical journey. Major loses a core function. Minor has a usable workaround. Cosmetic is limited to appearance. These labels describe observed impact. Release priority remains with your team.
{{#if empty(qa.issues)}}
No defects were logged in the observed pairs. The coverage gaps above still apply.
{{else}}
{{#each qa.issues}}### {{ item.key }} · {{ item.severity }} · {{ item.summary }}

Impact: {{ item.impact }}

Affected pairs: {{ item.affected }}

Steps:

{{#each item.steps}}{{ item.number }}. {{ item.text }}
{{/each}}
Actual: {{ item.actual }}

{{/each}}{{/if}}
Evidence identifiers refer to copies reviewed for the private handover. Please keep the material within the agreed recipient and custody scope. Reply with this revision to acknowledge which report you received. If you want a fix checked, share the issue keys and replacement artifact references privately.
