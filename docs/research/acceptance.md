# Desktop acceptance scenarios

Section 29 of the build brief asks for eleven complete journeys. The [desktop checks](outcomes.md) exercise parts of each one using disposable workspaces, fictional accounts and local services. Each final column describes a separate demonstration still needed before calling the whole journey complete. For each demonstration, keep the same user and workspace across steps unless the test explicitly changes them. Check the delivered artifact and the underlying records after reopening the app.

| Scenario | Local exercise | Checks | What remains to demonstrate |
| --- | --- | --- | --- |
| A. First use | Upload a fictional résumé from a fresh profile. Check a profile fact against the file, challenge an opportunity, edit the plan, activate it and reopen the saved first offer after restart. | first-start, provider-discovery, specialists, first-choice, home-recipient, check-ins, resume-business | Repeat with an unprompted person and a live provider. The local test uses fictional research pages and checks what the simulated provider actually received. |
| B. General assistant | Schedule research, save a cited report and answer a follow-up from its original revision after restart and a model change. | agent-guidance, check-ins, check-in-ai, chat-model, side-chat, scheduled-research | Check the quality of source selection and grounding with independently operated providers. |
| C. Autonomous team | Run specialists together, restart with one blocked assignment and check the delivered revision against the original sources. | chat-team, channel-roster, channel-alerts, agent-powers, agent-settings, agent-notifications, notice-routing, channel-folders, chat-queue-steer, chat-automatic-routing, chat-composer-tokens, chat-composer-combined, agent-attention, task-handoff, agent-finish, chat-deliverable, chat-file-previews, chat-team-recovery, run-record, chat-quota-recovery, agent-profile-request, chat-team-post | Repeat with an independent live reviewer and verify the historical metadata as well as the bytes. |
| D. Long-running work | Follow work on another local engine after closing the desktop. Reopen the chat after a worker crash and settle a lost reply. Check that retry happens only after the owner confirms the action failed. | chat-jobs, background, chat-drafts, chat-shared, remote-continuation, chat-lost-action, routine-wait | Check recovery when a service cannot provide a receipt and the owner cannot tell whether the action succeeded. |
| E. Job search service | Follow one fictional candidate through consent, matching, CV review, handoff, interview and a weekly report after restart. Recheck a customer payment with a local provider. | careers, careers-interview-calendar, calendar-check, first-day, customer-brief, customer-records, careers-engagement, careers-employer-emails, careers-payments, careers-application-bridge, legacy-erasure, job-service-upgrade | Verify a supported board submission and genuine payment evidence. A self-report or a manually linked entry cannot confirm either one. |
| F. Content production | Research a brief, incorporate footage, approve three formats and reconcile the imported assets, downloaded files and final charge. | content-caption-editor, content-pause-cut, content-campaign-review, content-spend, content-sourced-campaign, chat-paid-media | Verify the actual price and delivered media with a live provider. Local quotes can have an unknown price. |
| G. Workflow generation | Generate and edit a workflow from a written request. Restart, restore the missing connection on one branch and check completed work was not replayed. | workflow-preflight, workflow-connections, workflow-insertion, workflow-history, routine-history, routine-thread, workflow-generation, workflow-typed-tool-input | Check the same recovery when a remote service processes a request but its confirmation is lost. |
| H. Dashboard generation | Ask for a dashboard in chat, revise it and reconcile new source records after refresh and scheduled capture. | dashboard-decisions, dashboard-records, dashboard-reports, dashboard-chat | Observe the scheduled refresh across a real sleep cycle. The test moves the due time in a stopped engine. |
| I. Playbook deployment | Install a customised release in a clean workspace. Preserve edits, exclude customer files and mailbox bindings and require fresh approval for the first delivery. | playbook, market-sharing, market-app-guide | Check distribution between independently administered organisations with different connector policies. |
| J. Proactive work | Deliver the same stock event three times across restart. Check one permitted action and one notification. Test both declining a supplier quote and approving it once. | home-work-review, home-primary, home-arrival, approval-window, proactive-stock | Verify notification delivery on native desktops and reconcile a lost acknowledgement from a real service. |
| K. Failure recovery | Test interrupted saves, stale edits, failed sign-in, restoring a backup and a worker crash after a confirmed action. | workflow-insertion, workflow-autosave, chat-queue-conflict, plugin-sign-in, backups, chat-meeting-recovery, invitation, account-access, remote-continuation, chat-lost-action, careers-application-bridge, chat-quota-recovery, job-service-upgrade | Combine an outage, an expired login, a crashed worker, an interrupted operation, missing tools and a failed upgrade. Reopen a damaged disposable copy and verify recovery without data loss or duplicate work. |

### A worker restart in one conversation

For D and part of K, the [desktop check](../../ui/tests/e2e/remote-continuation.spec.ts) runs two temporary engines on loopback. Playwright runs the built UI with desktop connection settings in Chromium. The client pairs as a member of one workspace on the second engine and starts a chat there. The window and first engine close before the agent calls a local log. The test kills the worker after confirmation while the simulated model is still answering. On restart the model asks for the same action again with the same key. Both calls are permitted. The log counts every request and returns a new reference each time. The test checks one request, one unchanged receipt and the same reference in the reopened conversation. This covers a confirmed action on one machine. Native shell shutdown, a lost acknowledgement and live model recovery remain untested here.

### One fictional job search

For E, run `cargo test --locked --offline -p chausar-careers --test engagement` separately. The [engine test](../../crates/careers/tests/engagement.rs) keeps one candidate through consent, duplicate detection, matching, reviewed submission and an employer reply to a separate approved email about that submission. It checks the interview, weekly report, customer links, payment record and Numbers totals after restart. The board, email and calendar services are simulated. Repeating the submission produces no second action. The manual payment counts in the owner's books and stays pending for provider verification. The test sets no business terms.

### A payment the provider confirms

Also for E, run `cargo test --locked --offline -p chausar-careers --test customer_payments`. This [separate test](../../crates/careers/tests/customer_payments.rs) checks a customer payment to the job search service. A provider on loopback answers in the Razorpay and Stripe formats and signs its Stripe events. The earlier journey keeps the payment unverified because the entry was typed in without a payment link.

Entering a payment in the books marks the entry as cleared. Provider confirmation through `careers.payment_check` requires agreement between all three records.

- the receipt for a payment link made here, with the candidate as its reference
- the book entry, which names that link and has the same amount and currency
- the answer from the same provider account confirming a single payment in full, outside test mode, for the same link and candidate

The [desktop check](../../ui/tests/e2e/careers-payments.spec.ts) uses the Razorpay connector with a fictional service on loopback. In **People**, open the candidate and find the book entry by its exact reference under **Payment records**. Choose **Link this entry**, then **Check with provider**. An unpaid link leaves one open question for the team. Return to the same page and choose **Check with provider** again when the customer says they have paid. Opening the page makes no provider request. A check reads status only and can save a confirmation or a question locally.

- A different amount or currency in the books stops the check before any lookup. A short payment or a different currency reported by the provider stays unverified. If the original account is gone, its replacement is never asked.
- A matching payment clears the question. Reopening with the provider away still shows one confirmation and the original book entry, with no new request. A confirmation made before manual linking appears here too.

The engine test also covers these cases.

- A correctly signed event for a payment the provider cannot find starts a check and leaves the payment unverified. A wrong signature, changed body or old timestamp stops the check before it starts.
- A different link or candidate, two payments on one link and test mode all leave the entry unverified.
- Repeated events, fresh signatures on the same event and concurrent checks produce one confirmation. A second entry for the same link stays unverified.

The signed event goes through an ordinary workflow with a signed web address. It only prompts the check, and the provider's own answer decides. Confirming adds no money to the totals. The Razorpay cases use its status answers only, because workflow addresses do not read Razorpay's signature header. A refund after confirmation is not detected. No live provider was contacted.

### Checking the desktop journeys

Run `node scripts/check-outcomes.mjs --scenarios --files` to select the checks above. Use `--scenarios` before the report and output paths to check the evidence from that run. See [how to run the checks locally](outcomes.md#repeat-locally) for the test environment. Do not use a personal profile for recovery tests.
