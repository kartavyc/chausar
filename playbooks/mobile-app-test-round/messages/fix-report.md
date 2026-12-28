---
id: fix-report
title: Targeted fix verification report
channel: document
audience: client
purpose: Explain which observed defects have comparable repeat evidence on replacement builds.
subject: "{{ qa.app }} fix check | {{ qa.revision }}"
approval: always
variables: [qa, params]
---
# {{ qa.app }} targeted fix check

Revision {{ qa.revision }} · agreed fix scope {{ qa.scope }} (agreed {{ date(qa.approved_on) }}) · {{ params.desk_name }}
Baseline revision: {{ qa.baseline }}.

Only the failed pairs listed below were eligible for this fix check. Previously passing, blocked and unrun baseline pairs are outside this follow-up. The baseline report remains the coverage record.

{{#each qa.builds}}- {{ item.platform }} {{ item.version }}, build {{ item.build }}, artifact {{ item.artifact }}
{{/each}}
Findings verified: {{ qa.verified }}. Findings still open: {{ qa.open }}.

A verified finding needs two comparable baseline failure observations on each affected pair and two fresh passing observations on each of those same pairs. A remaining failure, blocked or omitted pair, or insufficient repeats leaves the finding open.

{{#each qa.issues}}## {{ item.key }} · {{ item.status }} · {{ item.summary }}

{{#each item.rows}}- {{ item.cell }} · {{ item.device }}: {{ item.status }}. {{ item.detail }}
{{/each}}
{{/each}}Evidence identifiers refer to reviewed private copies. This check applies to the listed replacement builds and devices. Please contact us through the agreed private route if an open finding needs a new scope.
