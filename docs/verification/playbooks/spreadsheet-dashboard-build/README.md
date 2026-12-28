# Spreadsheet dashboard build verification

The strict playbook check passed with 87 steps across seven fictional scenarios, zero errors, zero warnings and zero blocked checks. The checker used the existing round-b engine and isolated temporary Chausar and Codex homes. All messages and approvals used local stand-ins.

| Scenario | Steps | Evidence |
| --- | ---: | --- |
| Build and handover | 35 | Read two pinned exports. Recalculated three months and read back the actual XLSX Overview values. The file had five tabs and the Overview held zero formulas. Outreach sent one workbook after exact approval. Same-edition reruns before and after an hour produced no duplicate. A receipt marked the edition delivered. Client acceptance unlocked one ₹7,200 draft, including a repeated billing run. |
| Missing controls | 9 | A missing file and a missing October control row held the edition. |
| Duplicate events | 10 | Case variants of the same event ID and reuse of a project edition reference each held the work. |
| Formulas and mismatch | 12 | Formula-shaped category data, a changed input checksum and a one-paisa difference each blocked delivery. The changed bytes were refused before reading the table. |
| Recipient changed | 9 | An approval attempt after a recipient change produced no send to either address. |
| Consent missing | 4 | A qualified project without active authority held the edition before source reads. |
| Refresh owner changed | 8 | An approval attempt after a change to the operator named in the delivery grant produced no send. |

## Recomputed from the fictional exports

A separate Python CSV calculation counted events and summed integer paise from the six source rows. It reproduced the three independent control rows and confirmed that the category subtotals rolled up to each month's net sales. The strict scenario verified these values in the workbook after writing and reopening it.

| Posting month | Sale events | Return events | Gross paise | Return paise | Net sales (INR) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2026-09 | 2 | 1 | 170025 | 10025 | 1,600.00 |
| 2026-10 | 1 | 0 | 8999 | 0 | 89.99 |
| 2026-11 | 1 | 1 | 32500 | 50000 | -175.00 |

The workbook contains Overview, Categories, Reconciliation, Definitions and Refresh. Categories includes zero rows for the approved categories with no events, and November shows a negative net amount for Fasteners. Reconciliation repeats the observed and control values for each of the four measures, with a zero difference and the corresponding control row. The Refresh tab names Kiran Pal and shows the due date of 5 January 2027. Both sent messages are in [the test correspondence](the-story.md).

## Local reproduction

Run from the checkout with the supplied round-b binary.

```sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/chausar" "$scratch/codex"
export CHAUSAR_HOME="$scratch/chausar" CODEX_HOME="$scratch/codex" CHAUSAR_KEY=file
unset CHAUSAR_LIVE_CODEX_HOME
target-parity-local/round-b/merged27c/bin/chausar playbook check \
  --home "$CHAUSAR_HOME" --json --strict playbooks/spreadsheet-dashboard-build
```

Client-side rendering and filter review on actual devices remain manual. The pilot depends on the client's separately produced monthly close controls and written authority. Refreshes, downstream sharing and retention are managed by people. Invoice issuance also remains manual.
