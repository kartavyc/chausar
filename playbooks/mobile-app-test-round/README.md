# Mobile app test round with evidence

A release owner commissions one functional QA round against explicitly named Android or iOS artifacts. The desk uses tester-supplied observations to prepare a private coverage matrix, deduplicated bug list and one targeted verification of reported fixes. The owner handles access, testing arrangements, copy review, private delivery and any billing approval.

## Set up and commission a round

1. Preview and install the playbook in a private workspace. Enter the desk name, agreed fixed fee and billing terms. Connect an owner mailbox only if you intend to activate the permissioned inquiry workflow. Set workspace billing details in Settings and link a customer with a billing address when scoping the round.
2. Create a Mobile release test round directly or stage an inquiry with a stable release key and written permission for one reply. Activate the weekly inquiry routine only when it should process that queue. It prepares a reply for approval. Use the synthetic [sample baseline](samples/baseline.md) to explain the format.
3. Move the round from inquiry to scoping with `objects.move` event `scope`. Fill the scope fields and `round_plan`. Confirm authorized staging or sandbox access, synthetic accounts, whether payments are excluded or use provider test mode, and the written scope and private custody arrangements in `scope_ref`. A request for tester manipulation, live data or a security assessment can be moved to declined with `decline`.
4. Run **Approve the release matrix** with `round_id`. Compare the reviewed snapshot with the client's written agreement and fee. Approve to collect evidence against the exact snapshot. Create a fresh scope if the client changes the build, targets or criteria after approval.

## JSON inputs

Set `round_plan` in the round's fields as a JSON object. Identifiers are short opaque codes the owner can look up privately. The date records when the client approved this written scope.

```json
{
  "scope": "SCOPE-27",
  "approved_on": "2026-12-15",
  "builds": [{"platform": "Android", "version": "2.4.0", "build": "410", "artifact": "QA-AND-410"}],
  "devices": [{"id": "D1", "platform": "Android", "model": "Pixel 7", "os": "Android 14", "kind": "physical"}],
  "flows": [{"id": "note", "name": "Save a fixture note", "criterion": "The note appears after restart.", "payment": false}],
  "cells": [{"id": "D1-note", "device": "D1", "flow": "note"}]
}
```

Enter one build per platform and every agreed flow-device pair explicitly. An approved plan can contain up to two builds, 12 distinct device targets, 20 flows and 48 pairs. Use `physical`, Android `emulator` or iOS `simulator`. Include only builds, devices and flows used in the agreed pairs.

Fill `attempt_ledger` with the plan's `scope`, `rows` and `issues`. Use these keys for each row and evidence item.

| Element | Required content |
| --- | --- |
| Row | `cell`, `device`, `build`, `artifact`, `status` and `attempts`. Use `pass`, `fail`, `blocked` or `not_run`. |
| Attempt | Opaque `tester` code, unique `run`, unique evidence `ref`, SHA-256 `digest` of the redacted capture, UTC timestamp `at` to the second, `kind` of `screenshot` or `recording`, and `review: redacted_reviewed` after human review. Optional `log` is a separate opaque ID for a reviewed excerpt. |
| Failed row | `findings` lists the issues observed on that pair. Each capture in a failed row lists the specific findings visible in that run. Use matching failed observations for repeat counts. |
| Blocked or unrun row | Give a specific `reason`. Use `attempts: []` if there is no capture. Unrun rows always have an empty list. Omitted pairs are reported as not run. |
| Issue | `key`, `flow`, a stable `symptom` code, `summary`, `impact_code`, `impact`, `steps` as a list, and `actual`. Map observed impact with `release_stop`, `core_flow_lost`, `workaround` or `appearance`. |

Allow up to five independent observations per pair, up to eight findings per pair and 80 distinct findings per round. A capture is evidence of the cited run only. If a pair has mixed results, record the reproducible or intermittent failure and describe which behavior varies in the finding. Include only observations of that failure in its repeat count. Keep release priority with the client. Compare similar symptoms with the tester before deciding whether they describe the same issue.

## Review, hand off and verify fixes

- Run **Review a baseline or a targeted fix check** with the round ID and `phase: baseline`. The workflow reconciles all pairs and rejects out-of-scope or reused evidence. The review shows the full client text. Approve it only after comparing each claim to the redacted copy. The approved text is saved in `baseline_report`. Take that text and the reviewed copies to the client's agreed private route.
- Run **Record the private baseline acknowledgement** with the round ID, exact `revision`, opaque `receipt_ref` and `received_on` date after verifying the authorized recipient's private reply.
- For the included follow-up, enter `retest_ledger` with the baseline `scope`, `baseline_revision`, a separate agreed `fix_scope` and `approved_on`, selected failed pair IDs in `targets`, exact replacement `builds` and fresh `rows`. A failed retest row and each matching capture must name the original findings it witnessed. If a different failure prevents a comparison, record the affected pair as blocked and track the new symptom separately.
- Run the same review workflow with `phase: retest`. Check the approved `retest_report` separately. An issue closes only with two confirmed baseline failures and two fresh passes on each affected pair. A later artifact can pass selected checks while other pairs remain open.
- Run **Review and issue the one-off QA invoice** after the receipt month closes. An acknowledged baseline with observed pass or fail results is eligible for a single fixed-fee draft. Retest does not add a fee. The owner reviews the actual invoice and approves issue separately in Money, then uses the private route for the issued invoice and prepared note.

## What the owner handles

The playbook checks reviewed metadata and prepares reports. The owner or their authorized tester handles installation, staging accounts, device testing and any use of tools such as Maestro or Appium outside Chausar. Store enrollment and release decisions stay with the developer.

Review every screenshot, recording frame, metadata item and log excerpt before entry. Keep originals, copy locations and credentials out of the ledger. The owner checks copy accessibility, redaction, authenticity, private recipient, retention and deletion outside the playbook. IDs, digests and review flags help reconcile records. They cannot establish what an unseen artifact contains. Keep any text or artifact with private data out of the workflow and its run history.
