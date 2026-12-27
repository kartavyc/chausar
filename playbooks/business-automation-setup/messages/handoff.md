---
id: handoff
title: Accepted build and owner handoff
channel: email
audience: client
purpose: Hand back the tested revision and instructions for operating or pausing it.
subject: "Enquiry flow handoff for {{ fields.firm }}"
approval: always
variables: [fields, suite, params]
---
Hello {{ fields.firm }} team,

Here is your handoff for build {{ fields.accepted_build }}, against scope {{ fields.scope_revision }}.

- The flow takes a new submission from {{ fields.trigger_name }} into {{ fields.sheet_name }} and emails the internal recipient listed as {{ fields.alert_role }}. The key for matching rows is {{ fields.dedupe_key }}.
- The sandbox log is {{ suite.evidence_ref }}. It records the normal entry, two invalid entries, replay, an ambiguous write, revoked access and the pause drill.
- Your account owner controls the flow and its app grants. Keep the field map, the sandbox log and your pause drill notes in your own workspace.

If an entry goes missing or appears twice, pause the trigger in your automation workspace, then check queued runs and any retries. Use the form's submission IDs and the tracker to work out which entries need manual help. Check the internal mailbox before repeating a notice. Resume manual intake until the correction has passed a fresh sandbox suite and you have approved the build again.

For the review, record the distinct submissions in one complete observation window, the number with one matching row, the exceptions, and any duplicate rows or notices. Time the same number of comparable enquiries in your manual sample, including time spent on checks and repairs. We'll compare those figures with the target on the scope sheet.

{{ params.service_name }}
