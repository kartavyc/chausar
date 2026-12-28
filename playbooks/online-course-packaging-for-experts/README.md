# Online course packaging for experts

Package one English module from an existing workshop. The pilot covers one to three lessons, practice activities, a scored task for every stated outcome, and a private instructor edition with the answers and source ledger. The expert approves facts, rights and the exact private handoff. The course desk owns the scope, release record and invoice.

## Open a commissioned pilot

1. Record a consented enquiry in **Course pilot requests**. The enquiry workflow prepares one reply for owner approval and ties it to the original recipient and request. Use the proposal and intake documents in the existing private thread.
2. Move the resulting **Course client** through Quoting to Commissioned after written agreement. Record the learner and prerequisites, English delivery, the private destination as named by the expert, and the signed quote reference.
3. Create one **Course package** for the signed pilot. Assign a permanent lowercase key with letters, numbers and hyphens, starting with a letter. Keep that key and record for all corrections. Link an invoice organisation before acceptance. Start at edition 1 with the written editing and learner-distribution mandate.
4. Enter the manifest in the package's JSON field. [The synthetic lesson fixture](fixtures/ruler.yaml) shows a complete two-lesson example. The record's edition, quoted scope, and named destination must agree with the manifest.

| Manifest entry | Required evidence |
| --- | --- |
| `edition`, `destination`, `quote_ref`, `claim_scope` | Exact edition, named destination, signed quote reference and `ordinary-education`. The owner confirms the subject and claims fit this scope. |
| `sources` | One row per candidate teaching segment, up to 18. Use a stable `id`, source `label`, original `revision` and exact `locator` such as a time range or page and section. An `excluded` row contains a reason and excludes any excerpt. |
| Included source rows | Set `disposition` to `used` and enter a checked `excerpt`. Include `licence` with `owned` or `licensed` status, rights holder and evidence reference, exact destination, edit and learner distribution grants, an expiry date or explicit `none`, and any required credit. |
| `lessons` | Assign unique IDs and titles, a source-grounded explanation, a practice prompt, and source IDs. Map every included source to at least one lesson. |
| `outcomes` | Describe what the learner can do. Supply one assessment with a prompt, rationale and source IDs linked to that lesson. A quiz has three to five choices and a one-based correct option. A practical task has a model answer and a pass criterion. |
| Optional `media` in a lesson | Supply existing clip and caption filenames, a complete text alternative that describes any teaching shown only visually, and the human media review reference. Keep the actual media in the agreed private route. |

The workspace generates Markdown files with heading order, separate learner activities, text alternatives and an instructor-only answer guide. Source excerpts are data. Keep excluded content, learner records, passwords and personal media out of the manifest and any drafting context.

## Run the package workflow

Use **Prepare and accept a course package** with the package record ID.

| Action | When and what to enter |
| --- | --- |
| `prepare` | After validating the register and lesson scope, build or re-read the two files in `courses/<pilot>/r<edition>/`. Use the rendered handoff and verify both fingerprints before sharing through the agreed private route. |
| `accept` | Obtain the expert's written approval naming both fingerprints, the exact edition and destination. Enter `evidence_ref`, `delivery_ref`, `learner_sha`, and `instructor_sha`. Inspect the access and test record and confirm the owner question. |
| `hold` | Enter `evidence_ref`, `reason_kind`, and `reason`. Use `rights_withdrawal` to mark the overall source mandate withdrawn. Arrange restrictions with the expert if the files already left the desk. |
| `correct` | Use the same evidence fields to open a fresh edition from Reviewable, Accepted or Held. The included `client_revision` covers one pre-acceptance correction. Use `factual_error`, `accessibility`, `rights_withdrawal`, or `stale_files` for the corresponding evidence-backed issue. Update the manifest to the new edition and run Prepare again. |
| `invoice` | Once the acceptance month closes, check the accepted revision again and confirm the quote and buyer. The engine drafts or finds a single invoice for this package. The owner checks the draft, issues in Money and shares the issued file. |

Keep stored revision paths intact. A disputed version belongs in the correction log, with its fingerprints preserved. Use the change history to investigate an interrupted transition. If a correction was saved but the stage move failed, finish the saved reopening on that same record before preparing again. If a draft invoice already exists and you hold or correct an edition, pause issue until current acceptance and the agreed fee are reconciled. An issued invoice keeps its number. Handle any agreed adjustment in Money.

The workflow checks source coverage, evidence references, expiry dates, rubric shape and generated file bytes. The expert verifies actual permissions, factual accuracy, assessment validity, caption accuracy, keyboard navigation, playback, transfers and removals. The current scope produces editable text and test evidence. Media editing, rendering PDFs, uploading to a learning platform and public publishing are outside this pilot.
