# Mobile app test round verification

The three scenarios use fictional release owners, synthetic tester observations and stand-in email delivery. Evidence IDs and digests are fixture data. They point to no real app, personal data or media. The scenario approvals and the issued invoice are local engine test actions.

| Scenario | What the strict check verifies |
| --- | --- |
| [Release round](../../../../playbooks/mobile-app-test-round/tests/release-round.yaml) | The written matrix freezes two platform builds and seven pairs. Two pass, three fail, one is blocked and one is unrun. An owner can hold the report. After approval, a mismatched receipt cannot advance the round. A stale capture, reused digest or wrong baseline is refused in the later fix batch. One insufficiently repeated fix remains open in preview. The approved batch verifies one finding and carries one forward. Billing waits for month close and the owner can hold the draft. Issue and replay leave a single invoice. |
| [Access held](../../../../playbooks/mobile-app-test-round/tests/access-held.yaml) | Missing staging access holds commissioning, the fake tester request is declined and an inquiry without permission releases no message. When an OTP blocks one pair and the remaining six are unrun, the client can acknowledge the coverage report and the invoice count stays unchanged. |
| [Misbound evidence](../../../../playbooks/mobile-app-test-round/tests/misbound-evidence.yaml) | Two consent records with the same release key produce one inquiry record and one reply. A duplicate pair, reused capture, wrong artifact, missing redaction review or competing issue keys cannot produce an approved report. |

## Outputs reviewed

- [Baseline report](../../../../playbooks/mobile-app-test-round/samples/baseline.md) and [targeted fix report](../../../../playbooks/mobile-app-test-round/samples/retest.md) are the saved report bodies from the successful synthetic flow.
- [Stand-in correspondence](transcript.json) contains the two inquiry replies that reached the fixture outbox. The proposal, intake and decline are document previews and are asserted by their respective scenarios.
- [Issued invoice note](issued-invoice-note.md) was rendered from the one-off test invoice after scripted owner approval. Reports and the invoice note were retained locally for review.

## Run the strict check locally

From the repository root, use the prebuilt CLI with throwaway homes.

```zsh
round_check_dir=$(mktemp -d)
trap 'rm -rf "$round_check_dir"' EXIT
mkdir -p "$round_check_dir/engine" "$round_check_dir/codex"
env -u CHAUSAR_LIVE_CODEX_HOME \
  CHAUSAR_HOME="$round_check_dir/engine" CODEX_HOME="$round_check_dir/codex" CHAUSAR_KEY=file \
  target-parity-local/round-b/merged27c/bin/chausar playbook check \
  --home "$round_check_dir/engine" --json --strict playbooks/mobile-app-test-round
```

Device execution, evidence capture and redaction, identity checks on private receipts, and delivery of reports and issued invoices remain with the owner or authorized tester. The scenarios exercise the playbook's local workflows and approval paths.
