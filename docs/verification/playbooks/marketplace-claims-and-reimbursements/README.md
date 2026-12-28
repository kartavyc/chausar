# Marketplace claims and reimbursements verification

The supplied prebuilt Round B CLI ran the strict check in temporary Chausar and Codex homes with file-based key storage. The seller, portal, proof labels, provider answers and approval decisions were fictional. The three emails went through the checker’s stand-in mailbox. The strict check passed 85 assertions across four scenarios with zero warnings or blocked steps.

## Evidence

| Scenario | What the check establishes |
| --- | --- |
| [Indigo claims story](../../../../playbooks/marketplace-claims-and-reimbursements/tests/1-indigo-story.yaml) | A verified filing pack precedes the first portal receipt. An INR 700 award becomes INR 900 after a new-proof appeal, and a different claim is rejected at INR 0. The original proof alone cannot support an appeal. The filing and appeal reminders are each sent once in the sandbox, including after a repeat scan. |
| [Missing proof](../../../../playbooks/marketplace-claims-and-reimbursements/tests/2-missing-proof.yaml) | Missing proof, an expired cutoff, and an intact return marked as damage all stay in intake. |
| [Duplicate incident and credit](../../../../playbooks/marketplace-claims-and-reimbursements/tests/3-duplicate.yaml) | The same incident and item line block clearance even when the claim reason and identifier casing differ. A second record cannot reuse an existing portal claim ID. Conflicting copies of a settlement line across coverage dates are withheld. |
| [Changed cutoff](../../../../playbooks/marketplace-claims-and-reimbursements/tests/4-changed-cutoff.yaml) | A pending reminder tied to the old cutoff does not leave the stand-in mailbox after the owner puts the case back in intake and corrects the source and date. |

Read the [three sandbox emails and three client previews](indigo-correspondence.md), the [filing and appeal drafts](indigo-portal-drafts.md), and the [saved settlement statement](../../../../playbooks/marketplace-claims-and-reimbursements/samples/indigo-claim-statement.md). The story checks the saved file against the sample's SHA-256.

An independent calculation from the fictional settlement rows reproduced the statement. For claim NORTH-101 the INR 500 credit appeared in two exports and counted once. Its INR 50 reversal left INR 450 posted against the INR 900 award on 19 December. The next export added INR 450 and brought the variance to zero on 20 December. The INR 100 line with no sourced claim ID stayed unassigned in both runs. The check also confirmed that rerunning the accepted fixed fee generated a single INR 6,000 invoice draft.

## Scope and remaining manual work

The seller supplies and enters the relevant export rows, checks the exact rule and cutoff in the portal, reviews proof and files each claim or appeal. The owner verifies source coverage, approves reminder wording, shares private drafts and statements, and issues the service invoice. The statement compares cumulative awards currently on file with postings through the stated date. Ambiguous and pooled credits remain visible for manual reconciliation.

The template supports INR, a single tracked appeal per case and up to 1,000 rows per reconciliation query. Exact seller-account policy, permitted proof types and the current review route remain to be confirmed in that authorised portal. There is no India-wide deadline assumed from the supplied research. The sales and scoping estimates use incident volume, proof-review and handover time, and the owner's hourly value. Replace them after timing a pilot. The sample's fee is a fictional owner answer.

Two prebuilt-engine limits shape this pack. Outreach accepts five record conditions per reminder, so the owner also verifies sharing authority and the current time before release. An explicit Outreach approval expiry would allow the verified cutoff to gate release directly. The billing operation requires a completed period even for a once-only fee. Allowing once-only rules to use the accepted handover date would remove that dependency.

Implementation and local verification took about 17 minutes. The changed files are confined to the playbook and this verification directory.
