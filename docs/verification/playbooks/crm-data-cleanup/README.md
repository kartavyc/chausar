# CRM data cleanup verification

The supplied round B CLI passed `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/crm-data-cleanup` with no errors, warnings or blocked checks. The check used throwaway Chausar and Codex homes, the file key and fictional data.

| Scenario | Steps passed | What it proves |
| --- | ---: | --- |
| Delivery story | 46 | One approved referral in a stand-in mailbox. One source-pinned contact retirement with the same owner and stronger suppression on the survivor. The output preserves five unresolved groups, including a shared phone, different owners, a legal hold, a connected group of three and an eligible pair the steward left separate. The two billing runs produce one draft for the agreed amount after month-end. The scenario records a simulated restoration decision. |
| Incomplete authority | 16 | A missing backup blocks processing. A count mismatch and a role address as the sole corroborating endpoint block release. |
| Refuse or hold | 15 | A disallowed purpose and an unsafe spreadsheet cell are refused. A zero-retirement pack preserves both rows and reports the unresolved group. |
| Replays and replacements | 23 | A changed source fingerprint blocks analysis. Repeated approval with the same selection preserves a conflicting file and the original audit revision. An exact, existing cleaned file can be reused. A different selection cannot reuse a recorded approval. |

## Reconciliation and restoration

Bellwether's approved source contains 15 rows. The pack retains 14, retiring fictional ID `0002` into `0001`. The survivor retains owner `u-north`, changes its historical restriction from permitted to suppressed and gains one email from the retired row. Excess rows in candidate groups fall from seven to six. The five groups held apart contain 11 contact rows. The unowned standalone row remains unassigned.

The normal scenario asserts the full cleaned CSV as bytes, the retained source revision, the audit's file revision, the authority and count checks, and the steward's decision path. An independent local CSV replay restored all 15 original rows in order from the cleaned projection, prior values and retired row in the audit. The audit and cleaned CSV digests from that replay matched the controlled engine output. Isolated analysis accepted 100 rows and refused a 101st.

The owner-approved [referral introduction](referral-correspondence.md) was the only correspondence released by the test engine. The [steward handoff sample](../../../../playbooks/crm-data-cleanup/samples/steward-handoff.md) was rendered from the project figures. The proposal, intake request and invoice cover note were rendered and read locally.

## Operating limits

The playbook handles one approved CSV projection of up to 100 rows and 64 KiB. The steward maps the export, verifies identity and ownership, keeps a tested full backup and performs any staging, live changes or restoration. The operator verifies file revisions and handles secure transfer, disposal and invoice issue. Historical contact restrictions and format counts do not establish current sending permission or deliverability.

Intake and review time, labour cost and secure-workspace costs are estimates. Replace them with time records and actual costs from the first three projects. The research note's legal interpretation and vendor pricing comparisons remain items to check with the adviser or provider before relying on them.
