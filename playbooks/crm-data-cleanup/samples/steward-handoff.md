# Contact cleanup results for Bellwether Pumps

Hello Bellwether Pumps team,

We reviewed the contact export for **Bellwether December**. Here is the reconciliation for that export.

| Measure | Before | After |
| --- | ---: | ---: |
| Contact rows | 15 | 14 |
| Excess rows in candidate groups | 7 | 6 |
| Candidate excess as a share of rows | 46.7% | 42.9% |
| Rows with invalid email syntax | 1 | 1 |
| Rows with phones already in international format | 5 | 6 |
| Rows with invalid phone format | 1 | 1 |

The original row count equals the output row count plus the approved retirements. Each retirement explains one fewer excess candidate row. An excess count is the number of rows beyond the first in each group with a shared key. Some of those rows may belong to different people.

| Handoff details | Count |
| --- | ---: |
| Approved retirements | 1 |
| Candidate groups still open | 5 |
| Output rows without a recorded owner | 1 |
| Blank survivor fields filled from an approved duplicate | 1 |

The audit lists the exact reasons for holds and the prior values for approved changes. Format checks cover syntax. Before using any contact details, apply your CRM suppression list and check shared endpoints.

We will provide the CSV and private audit in our agreed file channel. Please test the file in staging using original IDs as text, and compare owner assignments, contact restrictions and any linked activity with your CRM backup. The pack is a file handoff. Your steward decides if and how to apply the changes in the CRM.

If a retirement looks wrong, pause use of this pack and tell us which record IDs are affected. If a change reached the CRM, use your tested backup and the audit to restore the original IDs, owner assignments, restrictions and links. Please confirm which pack you received and whether staging checks found a problem.
