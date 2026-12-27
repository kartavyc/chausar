# CRM data cleanup

Use this playbook to profile one contact export, review exact duplicate candidates with the client's CRM steward, and produce a versioned contact projection with rollback evidence. The operator and steward retain control of the source and any live CRM operation.

## First project

1. Install with the fixed project fee and the client's applicable invoice treatment. Activate the local workflows in a restricted workspace. The optional referral workflow uses your own mailbox and holds each introduction for approval.
2. Create a Contact cleanup batch with a unique folder key of 3–48 lowercase letters, digits or hyphens. Ask the client's CRM steward to confirm the written instructions, a tested full backup, owner and person key namespaces, and the number of contact rows in scope. Keep the backup and the mappings for related records with the client.
3. Save their approved UTF-8 projection as `crm-cleanup/<folder-key>/source.csv`. Record its SHA-256 from the file metadata (`files.get`) and set the batch to Ready via **Authorise**. Take the SHA-256 from the exact file the steward approved. A replacement requires a fresh batch and approval.
4. Run **Review and release a contact cleanup pack** with the batch record ID and `none`. Read the eligible survivor and retire IDs and the unresolved group reasons. Choose **Hold for the steward** while they confirm their selection. Run again with their exact comma-separated retire IDs (or `none` for an authorised no-retirement pack). Confirm the displayed decision only after checking the steward's written approval. On a storage failure, rerun with the identical source and selection. Existing files are reused only if their content and version match.
5. From the Released batch, obtain the exact revisions of `cleaned.csv` and `audit.json` in the project folder. Record which revisions the steward received via the agreed private channel. Enter their acceptance reference and choose **Accept handoff**, then run **Draft an invoice for an accepted cleanup project** once the handoff month has ended. The owner reviews and issues the invoice in Money and handles delivery through the agreed channel.

## Input and match rules

The projection has exactly these columns, in any order. Use UTF-8, CSV quoting for commas and a maximum of 100 contact rows and 64 KiB. Map the required columns from the client's export and keep their full original elsewhere.

| Column | Meaning |
| --- | --- |
| `record_id` | Original, unique CRM row ID. Import as text so leading zeros survive. |
| `person_key` | Stable steward-certified key for a single person in this export's namespace. Use blank when unknown. A household, address, account or company key cannot serve as a person key. |
| `owner_key` | Assigned CRM user or queue ID from the steward's roster. Use blank when unknown. |
| `full_name`, `email`, `phone` | Contact values from the source. The email domain can be lowercased. The phone must carry an explicit international prefix to be standardized. |
| `outreach_status` | `permitted`, `unknown` or `suppressed` as the source records it. These are historical CRM labels. |
| `legal_hold` | `yes` or `no`. A held row and every candidate connected to it are left unchanged. Decline a full-list hold. |
| `created_at` | A genuine `YYYY-MM-DD` creation date used to choose the oldest survivor. |

A candidate group is a connected set sharing an exact person key, a case-folded valid email or a format-valid international phone. Matching any one field only finds candidates. The workflow allows selection of exactly two rows sharing the certified person key, nonblank owner, consistent name evidence, and exact phone or a non-role email. It holds connected groups with a mismatch, a hold, invalid contact endpoint or conflicting known endpoints. Role addresses do not qualify as email corroboration. An empty name can be filled from its mate when the rest of the identity checks pass.

The survivor's existing nonblank values win, except that the strongest contact restriction survives. An oldest-date tie uses the smaller CRM row ID in lexical order. A missing owner is recorded as a gap and stays missing. Invalid endpoint values stay in the projection with a count for the steward. Basic syntax can be measured from the file. Phone assignment, mailbox reachability, fuzzy names, multilingual transliteration and relationships across exports require separate evidence.

## Staging, storage and restoration

Load the clean file in the client's staging tool with string identifiers and compare it against the backup, including suppressed contacts and linked activities. The output is a contact projection. The steward maps mandatory fields and handles updates, relationship transfer or any record retirement in the CRM. Track the next permitted campaign's bounce rate only if the steward already runs that campaign and supplies its results.

A discrepancy before any live change means withdrawing the pack and, if needed, opening a new batch. If the client already applied it, move the batch to Restoration, pause further imports and ask the steward to restore affected IDs, owners, restrictions and related activities from their tested full backup. The audit records each selected pair's full source projection, original row positions and every changed value. Unresolved groups show whether they contain any suppressed row. Record the steward's verification and restoration reference to close the case.

Agree on retention before accepting the export. Project files, file revisions and workflow run data can contain contact values and stay in the restricted workspace until removed under the workspace's retention process. The operator coordinates purging with the workspace administrator and must verify what remains in file versions, run history and backups before confirming disposal to the client. Keep workspace exports and public dashboard shares free of project data.
