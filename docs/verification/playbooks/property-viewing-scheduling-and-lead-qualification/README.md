# Viewing desk verification

The round B prebuilt CLI ran all three fictional scenarios in isolated temporary homes. Strict verification passed with zero errors, warnings or blocked checks. The scenario approvals, inboxes and invoices in this check are sandbox actions.

| Scenario | Evidence |
| --- | --- |
| Glass Fern | A broker-requested introduction, uniform property matches and a budget mismatch, deferred and approved reservations, a reminder sent once, an approved reminder suppressed after cancellation, a visit verified after its window, a separately consented follow-up and one invoice draft after two billing runs. |
| Clarification and permission holds | Incomplete fit data stays in clarification, expired permission stops a matching request, and withdrawal on another enquiry for the same address blocks a fresh reservation. A broker requesting prohibited screening cannot activate. |
| Reconciled duplicates | Repeated enquiry keys and overlapping host blocks prevent booking. After reconciliation, only one request claims the block. A reschedule requires another approval. The newly approved reminder stays out of the inbox after email permission is withdrawn. Unresolved and verified no-show counts reconcile separately. |

[Read the sandbox correspondence.](correspondence.md) The sample handover is the report rendered by the fixture workflow. The normal scenario checks that two verified reply intervals of 20 and 40 minutes yield a 30-minute median. It also reconciles two approved blocks to one attended and one cancelled. The duplicate scenario reconciles two approved blocks belonging to one enquiry.

## Reproduce locally

Run from the repository root.

```sh
pvs_run="$(mktemp -d)"
mkdir -p "$pvs_run/home" "$pvs_run/codex"
(
  export CHAUSAR_HOME="$pvs_run/home" CODEX_HOME="$pvs_run/codex" CHAUSAR_KEY=file
  unset CHAUSAR_LIVE_CODEX_HOME
  target-parity-local/round-b/merged27c/bin/chausar playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/property-viewing-scheduling-and-lead-qualification
)
rm -r "$pvs_run"
```

## Owner checks and limits

- Confirm current local privacy and communications obligations, approved intake wording and retention. The supplied research note is secondary evidence and does not establish current obligations or local attendance benchmarks.
- Keep the broker’s live external calendar as the availability source. The broker records exact prospect choices, property access, attendance and verified reply receipts, and applies suppression to withdrawals across their workflow. This pilot uses one host diary, whole-hour India-time blocks and email to the address the person authorised.
- The reservation writes the enquiry and slot separately with optimistic versions. An interrupted write is a hold that the owner reconciles against both records and the calendar. The pilot does not provide an external calendar transaction or ingest portal and chat exports automatically. The report workflow caps an individual query at 1,000 rows and refuses incomplete results.
- The example economics use estimated enquiry volume, review minutes, loaded labour rate and incremental tools. The owner replaces them with source counts, timed cases, payroll and actual charges. If comparing cost per attended viewing, use verified attendance and actual delivery costs for the same scoped period.
- Rust builds and tests were left to the coordinator under the round B instructions.
