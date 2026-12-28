# Spreadsheet dashboard build

Install this playbook for a shop or distributor that already exports sales and closes each month independently. The pilot produces one filterable XLSX edition per reporting window. The operator starts a fresh edition whenever the client refreshes.

## Set up the project and edition

1. Confirm the review decision, fixed fee and metric definitions in writing. Use the definition review workflow for ambiguous wording in a redacted brief.
2. Have the source owner approve read-only values from the two specific files. On the project, record the source owner, single recipient and approved scope. Enter the grant reference and refresh operator together in Release permission, for example `{"grant_ref": "OH-DATA-01", "refresh_owner": "Kiran Pal"}`. Agree who may use the workspace and when working copies should be removed. The client administers its own viewers downstream.
3. Upload the two approved CSVs to private Chausar Files. Keep the originals untouched. Use the paths and SHA-256 checksums shown by `files.get` with each file path. Confirm both checksums against the granted copies. Create an edition, set its final closed month and the next refresh date, and select its exact edition reference on the active or accepted project.
4. Connect the desk mailbox. Run **Prepare a reconciled sales workbook** with the edition ID. Inspect the generated tabs and the expected category and month in a desktop and mobile spreadsheet viewer before approving the exact attachment in Outreach.
5. Run **Record confirmed workbook transport** with the edition ID after Outreach reports a confirmed send. Save the client's separate acceptance with the edition reference and record the refresh rehearsal and actual preparation time. Mark the project accepted before using **Draft the agreed build fee**. The billing workflow requires a closed billing month covering the acceptance. The owner issues the draft in Money.

## Value-only input

Both files are comma-delimited CSV, one header at row 1, without notes, subtotals, blank records or extra fields.

| CSV header | Values |
| --- | --- |
| `event_id,posting_date,category,event_kind,amount_paise` | One row per posting event. Event ID begins with a letter and is case-insensitively unique across the file. Dates are `YYYY-MM-DD` as posted in Asia/Kolkata. Use `sale` or `return` and positive integer INR paise after line discounts and before GST. The source owner maps every row to `Fasteners`, `Safety`, `Tools` or `Other` in the private value export. The cap is 2,000 event rows and 100,000,000,000 paise per row. |
| `month,sale_events,return_events,gross_paise,returns_paise` | Three unique, consecutive `YYYY-MM` rows ending with the selected closed month. Obtain these counts and amounts from a separate month-close report under the same definitions. Include an explicit all-zero row if nothing posted in a month. Use nonnegative integers. |

Use the complete exports in the [normal scenario](tests/01-build-and-handover.yaml) to try the input locally. Label data preparation that uses helper formulas and paste only reviewed values into the export. Formula-shaped text such as `=1+1` in a category is refused. The delivered workbook uses typed values. For a local inspection, a trusted formula in a separate copy of Overview can compare net sales in row 2 with `=D2-E2`. Never use text from a source cell as formula code.

## Maintain the release

- If a missing control or duplicate posting holds the edition, have the source owner correct their export. Record the new checksum and authority before returning a held edition to intake. A conflicting edition reference requires a fresh reference.
- If the source owner revokes access, withdraw the edition or close the project and stop any waiting Outreach sequence. If a change is approved, update the grant and use a fresh edition. Outreach checks the project state, grant and refresh operator, named recipient, selected reference and edition state again before releasing.
- The refresh operator fetches the next pair of exports after month close, repeats the intake with a new edition and keeps the last verified workbook available until the replacement ties. Client acceptance, internal workbook sharing, source amendments, retention cleanup and access revocation are manual.
- After a partial build or an uncertain send, inspect both Files and Outreach before taking action. Use the original edition for receipt verification. Withdraw it and use a new reference if the owner needs to replace it. The playbook does not publish a dashboard link, connect to Sheets or run a hosted refresh.
