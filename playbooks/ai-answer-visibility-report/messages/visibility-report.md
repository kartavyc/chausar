---
id: visibility-report
title: Dated AI answer visibility report
channel: document
audience: client
purpose: Present the measurements, evidence links and comparison limits of an observation wave.
subject: "Visibility report for {{ result.name }}"
approval: always
variables: [result, params]
---
# AI answer visibility report for {{ result.name }}

- **Market** {{ result.market }}
- **Collection window** {{ result.start }} to {{ result.finish }} UTC
- **Frozen panel** {{ result.revision }}

Prepared by {{ params.desk_name }} from the observations supplied for private use.

## Coverage and interpretation

The panel planned {{ result.planned }} slots. We used {{ result.answered }} answers. There were {{ result.missing }} missing slots, including {{ result.absent }} with no observation supplied. The accompanying CSV has one row per planned slot, including any missing status and supplied reason.

A mention means that the owner confirmed the named entity in the answer text. Ambiguous names and different entities stay outside the mention count. The denominator is all usable answers on that surface, including answers with no confirmed mention. These measurements describe this sample. Answers can vary by session and time. Treat an appearance as evidence of a mention only.

{{ result.comparison }}

## Results by surface

{{ result.evidence }}

## Sources displayed in the answers

There were {{ result.source_count }} distinct displayed URLs. Each count is the number of usable answers in which that exact URL appeared. The links describe what the answers cited. Treat any factual claim or connection to a business as something to verify separately.

{{ result.sources }}
{{#if result.more_sources}}
The evidence ledger holds the rest of the displayed URLs.
{{/if}}
## Factual discrepancies flagged for review

{{ result.facts }}
{{#if result.more_facts}}
See the evidence ledger for the other discrepancies supplied with captures.
{{/if}}
## What to check next

{{ result.priorities }}

## Exact buyer prompts

{{ result.prompts }}

The CSV carries the answer text, adjudication and source URLs by slot. Some cells begin with an added apostrophe for safe spreadsheet import. Use the approved workspace record when checking the original wording.
