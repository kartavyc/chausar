# Local website care verification

The supplied Round B CLI ran `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/website-care-plan` with fresh temporary Chausar and Codex homes, a file-backed key, and the live Codex home unset. Strict result **pass**, with **89 assertions across four scenarios**, zero errors, zero warnings and zero blocked checks.

| Scenario | Assertions | Verified behavior |
| --- | ---: | --- |
| `alder-month` | 63 | Permissioned introduction, scoped provider roles, exact approval for a live edit, single active production reservation, edit-cap hold, failed smoke check, verified rollback, excluded checkout, reviewed and delivered report, repeated run, written renewal, held and completed offboarding, approved PDF invoice and repeat billing |
| `duplicate-month` | 7 | Both overlapping report records remain collecting. Zero messages leave and billing remains on hold. |
| `missing-evidence` | 8 | Disputed account control, impossible probe counts and missing recovery evidence fail the corresponding checks. |
| `withdrawal` | 11 | A report queued while the site was active stays out of the stand-in outbox after the site enters offboarding and scenario approval is attempted. |

Alder's fictional hourly schedule supplied 744 planned probes. The export contained 710 observations, including 708 successes and two failures. The report identifies 34 missing observations and computes 708 ÷ 710 × 100 = 99.72% over observed probes. The only accepted content edit reserves 35 minutes of 120, leaving 85. The licensed update has a separate rollback receipt and zero content-edit minutes. One invoice was issued for INR 5,500 after the handoff month closed. It retained the same number on repeat runs.

[The synthetic correspondence and rendered documents](the-story.md) record the client copy. The playbook sample is the exact December report from the stand-in outbox. The fixture hosts and recipients use `.example`. All provider receipts, observations, events and amounts are invented.

## Limits of this check

The operator performs WordPress, hosting, account and monitoring work manually. This run verifies records, decisions, approval gates and report math using supplied examples. Backup contents, live probes, a provider restore, credential rotation, grant removal, real mailbox delivery and real tax treatment remain outside this verification. The PDF came from the scenario printer. Money's finished-PDF result was checked, and the issuing workflow leaves the cover and PDF for the authorized owner to share together. The quote formula uses owner-entered amounts. Pilot labour, tools, recovery and model costs are estimates to replace with measured time and receipts.
