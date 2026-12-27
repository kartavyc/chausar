# Automation setup verification

The bundled Chausar CLI ran the playbook check in empty temporary homes with a file key. All clients, addresses, sandbox reports, amounts and choices below are fictional. Every delivered message went to an in-process stand-in mailbox with a scenario approval.

| Scenario | Assertions passed | Stand-in messages |
| --- | ---: | ---: |
| `journey` | 56 | 3 |
| `missing-scope` | 19 | 0 |
| `replayed-candidate` | 23 | 0 |

Strict verdict **pass**, with 98 assertions and zero errors, warnings or blocked checks.

- Studio Hari kept one project after the same invitation was entered twice. An alternate suite for the same build could not unlock handoff. A pilot with the wrong timed sample size left the follow-up open.
- Marble Kite had no invitation proof. The checks also kept Loom Rooms in discovery for an over-cap estimate, mismatched currencies and shared credentials.
- Loom Rooms held a candidate after the scope text changed and again after a replay made an extra row and the simulated timeout repeated a notice without alerting. It recorded rollback only after the pause and reconciliation evidence was confirmed.
- Studio Hari recorded 18 eligible IDs as 17 clean rows and one exception. Its matched sample saved 28 minutes (50 manual minus 22 in the pilot). The operations estimate was 275 (80 submissions times three operations, plus 35 in reserve) against an allowance of 300. The once-only billing run drafted ₹12,000 and did not create a second invoice.

## Stand-in correspondence

### One enquiry flow for Studio Hari

- Story time 2026-12-16 15:40
- From `con_formline` to `office@studio-hari.example`
- Prepared when step 2: the workflow find-requests ran
- Released when step 4: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Studio Hari team,
>
> Thank you for asking us about your enquiry process. We set up a single form-to-tracker flow with an email to the person on your team who takes the next step.
>
> Could you show us where one enquiry starts, where staff record it now and what they do if the same submission arrives twice? Please use an invented example. Tell us who owns the form and sheet, who should get the internal alert, and how many enquiries you normally handle in a month.
>
> We can use those answers to prepare a field map, a fixed fee and an estimate of the tool cost. Please leave passwords, access links and customer records out of your reply.
>
> Formline Setup
>
> If you would rather stop here, reply “stop”.

### Enquiry flow handoff for Studio Hari

- Story time 2026-12-17 15:40
- From `con_formline` to `office@studio-hari.example`
- Prepared when step 28: the workflow handoff ran
- Released when step 29: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Studio Hari team,
>
> Here is your handoff for build hari-r3, against scope hari-s1.
>
> - The flow takes a new submission from Quote enquiry form on submission into Studio Hari Intake / Enquiries and emails the internal recipient listed as Intake coordinator. The key for matching rows is Form ID and submission ID.
> - The sandbox log is hari-sandbox-r3. It records the normal entry, two invalid entries, replay, an ambiguous write, revoked access and the pause drill.
> - Your account owner controls the flow and its app grants. Keep the field map, the sandbox log and your pause drill notes in your own workspace.
>
> If an entry goes missing or appears twice, pause the trigger in your automation workspace, then check queued runs and any retries. Use the form's submission IDs and the tracker to work out which entries need manual help. Check the internal mailbox before repeating a notice. Resume manual intake until the correction has passed a fresh sandbox suite and you have approved the build again.
>
> For the review, record the distinct submissions in one complete observation window, the number with one matching row, the exceptions, and any duplicate rows or notices. Time the same number of comparable enquiries in your manual sample, including time spent on checks and repairs. We'll compare those figures with the target on the scope sheet.
>
> Formline Setup

### Enquiry flow review for Studio Hari

- Story time 2026-12-24 10:10
- From `con_formline` to `office@studio-hari.example`
- Prepared when step 42: the workflow follow-up ran
- Released when step 44: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Studio Hari team,
>
> Here is the review of build hari-r3 for 17 December 2026 to 23 December 2026, from the observation log hari-observation-01.
>
> - 18 distinct eligible submissions: 17 with one matching row and no outstanding exception, plus 1 that needed exception handling.
> - 0 eligible submission IDs produced an extra row or notice.
> - For 10 comparable submissions, the manual process took 50 minutes and pilot handling took 22 minutes, including checks and exception work. The difference (manual minus pilot) was 28 minutes. The target was 25 handling minutes or less for this sample.
>
> Please review the exception entries and their causes before expanding the route.
>
> Formline Setup

## Documents inspected

The following documents were rendered in the sandbox. The invoice note uses illustrative issued fields. The normal scenario checked invoice drafting and deduplication.

### Scope hari-s1 for Studio Hari

> # One enquiry flow for Studio Hari
>
> Scope revision hari-s1
>
> **Today's process.** The coordinator opens the quote form log each afternoon, copies enquiries to the Enquiries tab and checks the source ID before handing them to the estimator.
>
> **Proposed route.** Quote enquiry form on submission → Studio Hari Intake / Enquiries → internal email to Intake coordinator.
>
> | Item | Agreement |
> | --- | --- |
> | Field map | form + submission ID → Source ID; entered time → Received at; project type → Category |
> | One row per | Form ID and submission ID |
> | Typical submissions per month | 80 |
> | Estimated operations including retries | 275 (80 submissions × 3 operations, plus 35 in reserve) |
> | Monthly operations set aside | 300 |
> | Estimated monthly provider cost | ₹600 |
> | Approved monthly provider cap | ₹750 |
>
> You own the form, tracker, mail route and automation account. The named account owner checks the requested rights on each app and can pause the flow, withdraw access and go back to manual entry. The test uses fictional submissions and an internal test recipient.
>
> The setup fee is ₹12,000. We invoice once after you accept the handover. You pay the platform directly. The provider cost above is an estimate to confirm against your plan. We stop for a fresh scope and quote if the route or budget needs to change.
>
> The manual sample took 50 handling minutes for 10 submissions. Our target is 25 minutes or less for a sample of the same size. We count time spent checking alerts and resolving exceptions as part of that comparison.
>
> Before handover, we compare the tracker, run log and internal mailbox for a valid entry, missing and wrong fields, retries, simultaneous replay and an expired connection. We also rehearse the pause and manual recovery with you.
>
> If the plan fits, please confirm this scope revision, the setup fee and the monthly cap in writing.

### Sandbox review held for Loom Rooms

> The enquiry flow for Loom Rooms is on hold. Keep the manual intake process running.
>
> The current mapping, budget or permissions need a fresh scope review before this build can be accepted.
>
> The next review needs a fresh sandbox record for the build under review. If there was an ambiguous write, compare the form submission ID with the tracker before re-entering it. Check the internal mailbox as well before you re-send a notice. Ask the account owner to pause the route if a real destination could have been affected.

### Sandbox review held for Loom Rooms

> The enquiry flow for Loom Rooms is on hold. Keep the manual intake process running.
>
> The sandbox effects do not match the agreed test matrix. Review the recorded counts and resolve the failed case before retesting.
>
> The next review needs a fresh sandbox record for the build under review. If there was an ambiguous write, compare the form submission ID with the tracker before re-entering it. Check the internal mailbox as well before you re-send a notice. Ask the account owner to pause the route if a real destination could have been affected.

### Pause and reconciliation for Loom Rooms

> # Pause and reconciliation for Loom Rooms
>
> The account owner recorded this outcome for build loom-b8:
>
> The account owner paused the sandbox trigger, checked the queue and reconciled fictional IDs L-01 and L-02. The coordinator kept manual intake open.
>
> Keep the manual route active and reconcile new form submissions by their source ID. Recheck queued and in-flight work before resuming a corrected build. A fresh sandbox test and a new owner decision are required for another handover.

### Setup invoice INV/2026-27/0001

> Hello Studio Hari team,
>
> The attached setup invoice INV/2026-27/0001 was issued on 1 January 2027 and is due on 11 January 2027. The total shown on the invoice is ₹12,000. The invoice names the agreed setup and shows any taxes applied.
>
> Please refer to that invoice if you have a question about the fee.
>
> Formline Setup
