# Missed-call callback desk verification

The built Chausar CLI returned **pass** with **0 errors, 0 warnings and 0 blocked checks**. The three scenarios passed all 67 steps. The validator used fictional records, a stand-in mailbox and temporary homes. No actual calls, messages or account activity took place.

| Scenario | Steps passed | Evidence |
| --- | ---: | --- |
| Cedar Quay pilot | 45 | Repeated and later callback runs preserve one release. Provider evidence records a booking, an unanswered attempt and an unresolved result. A quote without independent evidence is held. The private handover reconciles all four missed IDs and shows a 42.5-minute median. Written acceptance produces one fixed-fee draft even when billing is rerun. |
| Withheld evidence | 10 | Message-only permission, an expired window and a recorded stop hold the callbacks. A later stop entry preserves the original suppression. A same-size export with a different event ID refuses the handover. |
| Repeated event and receipt | 12 | A repeated inbound ID blocks release until the duplicate is resolved. Reusing another case’s outbound ID is refused. An uncertain result stays on its original release, and later provider evidence after a recorded stop is preserved and flagged. Replaying that evidence leaves the same reconciled case. |

The [sample handover](../../../../playbooks/missed-call-callback-desk/samples/cedar-quay-handover.md) is the exact saved document from the normal scenario. Its SHA-256 is asserted in the scenario. The proposal, intake instructions and invoice cover note are rendered in the scenario. The private staff script is rendered when a callback is released. The introduction below is the only message that reached the stand-in mailbox.

## Synthetic introduction

- Date and time: 16 December 2026 at 15:40 in the fixture workspace
- Recipient: `desk@cedar-quay.example`
- Sender connection: `con_callback_desk`
- Subject: Callback desk for Cedar Quay Cabins
- Prepared: The scenario ran **Find permissioned introductions**
- Released: The scenario approved the pending email as a stand-in for the owner

> Hello,
>
> I’m writing to the team at Cedar Quay Cabins because you agreed to receive one note about missed inbound calls. Alder Callback Desk helps a named staff operator match missed calls to caller requests, check safe return times and reconcile what the provider actually logged.
>
> If you would like a brief scoping discussion, reply with the type of provider export you have and the role of the staff member who handles callbacks. Please keep caller details in your own system.
>
> Reply “stop” if you would prefer no further contact.
>
> Alder Callback Desk

## Reproduce locally

Run from the repository root with the existing build.

```sh
check_tmp=$(mktemp -d)
mkdir -p "$check_tmp/chausar" "$check_tmp/codex"
env -u CHAUSAR_LIVE_CODEX_HOME \
  CHAUSAR_HOME="$check_tmp/chausar" CODEX_HOME="$check_tmp/codex" CHAUSAR_KEY=file \
  target-parity-local/round-b/merged27c/bin/chausar playbook check \
  --home "$check_tmp/chausar" --json --strict playbooks/missed-call-callback-desk
rm -rf "$check_tmp"
```

The checked workflow relies on staff for provider export, receipt validation, calls, live pre-dial checks and suppression. Scope the pilot to one provider account and one serial operator, and preserve the caller-alias mapping in that account. The desk checks complete record sets up to the query limit of 1,000. The validator covers the draft and its deduplication. The owner reviews and issues the invoice in Money.
