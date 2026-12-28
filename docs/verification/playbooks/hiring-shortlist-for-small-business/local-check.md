# Hiring review desk verification

The supplied round B CLI passed `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/hiring-shortlist-for-small-business` with isolated Chausar and Codex homes and a file key. Fixtures and employer messages were synthetic. There were no external connections, messages sent or invoices issued.

| Scenario | Passed | Coverage |
| --- | ---: | --- |
| Normal | 28 | The exact blind worksheet in the sample, an explicit evidence gap, multiple passages, exact copy collapse, two independent owner choices, invalid choice refusals and repeated runs. |
| Duplicate | 34 | Two active copies hold review. An application edit and a role edit each stale a previous choice. Withdrawal holds review. Field erasure removes the code and excerpt from records and search. The agreed private handoff produces one 480,000-minor-unit draft, even on repeat billing. |
| Missing information | 18 | Missing and expired permission leave the excerpt query empty. An email-shaped identifier blocks the worksheet. The commercial qualification refuses an out-of-scope request. |
| Employer inquiry | 13 | An opted-in synthetic buyer gets one prepared draft. Withdrawal blocks approval, repeated runs leave one role intake, and the stand-in sender reports zero deliveries. |

Total 93 passed, zero errors, warnings or blocked steps.

In a separate, throwaway loopback engine, the application workflow ran with the same JSON definition and synthetic record types. A role amendment after the review question opened caused the answer to return `changed_while_waiting`. Withdrawing an application during another open question returned no excerpt rows on the second read and left the decision field empty. Forgetting its dedicated pseudonymous Person record scrubbed completed and waiting run inputs and outputs and cleared the open question. Erasing the named application fields then cleared the fields, their historical values and search results. This separate check exercised the workspace privacy operation, which the playbook scenario runner excludes from its deletion allowlist.

The four employer-facing templates were rendered and read, including the alternate GST quote. The workflow worksheet was compared with the exact synthetic worksheet text in the normal scenario.

## Limits confirmed

- A generic business CSV export contained the synthetic excerpt. Restrict workspace and export access and keep identity mappings, original files and contacts in the employer's own system.
- The desk checks structured input and obvious identifier patterns. The human verifies consent, redaction, provenance, role relevance and duplicate identity before using the worksheet. A current choice is an explicit owner answer tied to the role and application versions.
- Keeping or deleting earlier backups and other downloaded copies requires action by their custodian. The workflow checks expiry on review and the owner applies the withdrawal and erasure procedure. The employer handles applicant communications and interview logistics.
