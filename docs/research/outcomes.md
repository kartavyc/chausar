# What a person should be able to finish

Use this map for the changed desktop paths. See the [acceptance scenarios](acceptance.md) for the longer journeys and outstanding checks. Each row names the minimum number of cases in its test file. The proof is the assertion in the test, plus a saved file where indicated. A picture alone cannot verify permission checks, a finished export or a private workspace.

| Entry | Try to break the promise | Test | Minimum | Saved evidence |
| --- | --- | --- | --- | --- |
| Agents → First task | Reply with a suggestion or write in Hindi. Restart, reject a duplicate and retry a pending answer after losing write access. | agent-first-task | 3 | |
| Settings → AI backups | Give three accounts the same model. Exhaust two in order and verify that a pinned selection waits and a refusal stops. | ai-backup-order | 2 | |
| Settings → AI usage | Run a model and an agent in one workflow, restart and compare the daily breakdown with the exported costs. | ai-usage | 3 | |
| Start → Look for AI apps | Delay discovery, fail it and retry. Keep the key option available throughout and never claim that a failed scan found no programs. | provider-discovery | 1 | |
| Chat → Waiting for a program change | Keep current work going, review the new copy and withdraw the choice after reopening settings. | codex-busy-switch | 1 | waiting.png |
| Chat → Approval on another screen | Settle one answer, expire old reviews by the server clock and keep private browser control on the host. | decision-paired | 6 | |
| Chat → Overlapping decisions | Ask the same question in two chats, act on a file request and restart. Keep each answer with the request that asked for it. | decision-overlap | 1 | |
| Settings → AI limits in the sidebar | Show only the selected login’s recent usage in English and Hindi. Check the reset time and refresh the account. | rail-plan | 2 | rail.png |
| Settings → Usage by account | Open the right account usage from a wide and narrow sidebar. | sidebar-limits | 2 | |
| Settings → Managed Codex copies | Review a simulated update, cancel it and check that switching copies is separate. Test the host with a local fixture and keep controls private. | codex-copies | 5 | codex-copy.png codex-mobile.png progress.png |
| Settings → Automatic downloads | Turn on update checks without downloading. Review a separate download choice, reload and turn it off without switching copies. | codex-update-consent | 1 | download-consent.png |
| First use → Set up OpenCode | Review the Mac download, resume or cancel it in Hindi, then select a saved copy. Keep model choice, connection and workspace access separate. | opencode-install-review | 2 | opencode-progress-hi.png opencode-review-en.png opencode-saved-en.png opencode-model-en.png |
| Settings → Another Codex account | Cancel setup, resolve duplicate names, confirm a plan and model, then switch back after a restart. Use two fictional accounts in English and Hindi. | named-codex | 2 | |
| Settings → Choose an AI account | In English and Hindi, review two accounts with the same name. Change one business and check the other keeps its original choice. Refuse a stale review. | settings-accounts | 2 | overview.png details.png review.png |
| Start → Choose an AI | Choose where to work and explore one server without dismissing another’s welcome. Restore an unsent draft, its file and intended agent after setup. Check a failed connection first. | first-start | 7 | start.png explore.png resumed.png |
| Start → Try an example | Resolve a scheduling conflict and preview a reply before connecting an AI. Keep any existing draft in the chosen workspace. | try-example | 2 | schedule.png schedule-mobile.png choose-mobile.png schedule-draft.png |
| Setup → Resume | Keep each computer’s plan choice across reloads. Return to the requested document, resume a download and separate testing from saving. | start-resume | 7 | plans.png opencode-install-hi.png |
| Start → Choose a specialist | Skip, edit a template or choose examples from a history file. Verify that only reviewed examples reach the chosen AI after consent and only an edited, confirmed specialist is created. | specialists | 4 | |
| Start → Join a computer | Ask for the full link on the desktop and accept a short code on the host’s web page. Preview the role and spaces without using the invitation. Test cancellation, reuse and a saved login. | invitation | 4 | invite.png desktop.png |
| Start → Join from a phone | Join the selected workspace, read a conversation and send one reply in English or Hindi. Review shared text before adding it to a draft. | phone-member | 3 | |
| Settings → AI cache and summaries | Keep account and workspace choices separate after restart. Refuse stale changes and paired writes. Restore the default for one AI in English and Hindi. | provider-cache | 4 | |
| Browser → Supervised access | Assign a single site origin to a profile and revoke it after reload. Deny paired members and owners access to the controls. | browser-supervised | 3 | |
| Settings → Integration inventory | Inspect provider totals for a saved team in English and Hindi. Refuse a paired member both the report and the action behind it. | integration-inventory | 2 | |
| Settings → Member roles | Combine two roles within a linked device’s limits. Check the remaining access before removing one, then revoke the last role in English and Hindi. | device-custom-roles | 2 | |
| Settings → This device | Revoke one login across tabs. Retry a failed sign-out, archive the last space and forget a login during an outage. Check the other person still has access. | account-access | 5 | |
| Sidebar → Agent menu | Change read state, pin one row and open a side chat without disturbing the original draft. Check both menu layouts. | sidebar-agent-actions | 4 | |
| Sidebar → Server shortcuts | Navigate to AI usage, plans and server settings by keyboard in both layouts. Verify that switching computers removes owner controls and going back restores the correct workspace. | sidebar-navigation | 4 | |
| Side panel → Resize groups | Drag or use the keyboard, cancel a drag and restore separate sizes for two and three groups. | panel-split-heights | 2 | |
| Side panel → Files and discussions | Browse files and threads beside the active chat. Verify that a viewer only sees permitted discussions. | workspace-list-tabs | 2 | |
| Sidebar → Your agents | Open the latest chat, filter beyond 200 conversations and switch with an unsent draft and create a workspace from chat. Verify that a paired reader sees only allowed items. | sidebar-agents | 7 | desktop-folders.png filtered-chat-list.png narrow-hindi-drawer.png |
| Sidebar → Agent history | Use the keyboard or a narrow Hindi screen. Keep unsent drafts with their recipients, protect viewer permissions and leave other readers’ counts unchanged. | agent-navigation | 7 | menu.png narrow.png |
| Sidebar → Older chats | Find an older title after a thousand newer chats. Filter by access before filling a history page. | agent-history-pages | 1 | |
| Sidebar → Return to an agent | Find the unseen question, approval or browser takeover before a newer reply. Skip visible chats, keep drafts and leave the explicit Latest chat command unchanged. | agent-attention | 4 | |
| Settings → Display privacy | Hide previews in a second window. Keep a hidden photo unfetched until opened and show the original revision. Isolate local counts by workspace and account. | display-privacy | 2 | privacy.png privacy-phone.png |
| Agents → Workspace instructions | Check the model request after overriding and resetting a shared style. Protect a newer change while keeping a stale draft. | agent-guidance | 3 | |
| Routines → Relative dates | Choose a relative date for a particular input, preview its calendar date and revert to a fixed value. Preserve nearby text and numbers in nested arguments. | routine-dates | 3 | |
| Agents → Scheduled AI | Run a check-in on a separately selected account, return to agent defaults and repair a retired choice. Confirm other chats keep their settings. | check-in-ai | 3 | |
| Agents → First task and check-ins | Confirm the draft stays with the chosen agent. Preview a check-in, trigger it manually and pause it. | check-ins | 3 | check-in.png first-task.png |
| Home → Late arrival | Follow both source messages and edit a draft without sending. Correct one time in chat and check that even a missed update cannot leave an obsolete draft ready to copy. | home-arrival | 3 | times.png review.png |
| Home → Review work | Filter by money and open the finding. Switch workspace and try as a paired reader. Refresh must read saved findings without launching AI. | home-work-review | 2 | desktop.png phone.png |
| Inbox → Review files | Change the last file before approval, then reject one midway through another attempt. Never continue past a changed version. | approval-batch | 3 | review.png |
| Inbox → More → Allow for one hour | Choose the hour on two pending requests with a fast desktop clock. Both use one deadline and at most ten further writes. Test the eleventh. | approval-window | 2 | hour.png |
| Chat → Exclude a photo | Keep the original visible and exclude one image from future requests. Check what reaches the next request and what a second member can change. | chat-exclude-image | 2 | |
| Chat → Preview files | Preview the sent revision of images, video, Markdown, code, inert HTML and PDF text. Try to load external content, swap workspaces or download the wrong version. | chat-file-previews | 4 | |
| Chat → Deliver a file | Verify the exact revision and prior versions. Stop a reply after a saved change. Only the confirmed write belongs in the history. Keep the undelivered draft private. | chat-deliverable | 4 | handover.png history.png original.png |
| Chat → Interactive examples | Render the form and table from the agent’s own instructions. Confirm a deliberate send and keep the examples out of unrelated tool requests. | chat-reply-protocol | 2 | |
| Chat → Temporary question | Ask about active work. Refuse an unsupported question, keep the draft editable while open and verify there is no saved exchange or tool use. | chat-controls | 8 | btw.png |
| Chat → Side question in a group | Keep the question with the chosen agent. Reject the shortcut outside a conversation. | side-chat | 4 | |
| Chat → Find and pin messages | Step through older matches. Ignore delayed results after changing chat. Revisit a legacy list of 101 pins. Recover from the 20-pin limit and reach the oldest of 5,050 messages. | find-here | 5 | oldest-pin.png recovered-pin.png |
| Chat → Sidebar | Delay the chat. Focus a button or search, let it load, then type. The new message field must not take focus. | shortcut-contrast | 4 | |
| Quick switch | Start parallel helpers and open by keyboard on a narrow sidebar. The visible words must work as the spoken button name. | sidebar-activity | 6 | activity.png |
| Chat → Stop | Stop a slow response. Preserve the queue, allow a correction and leave a newer teammate reply alone. | chat-stop-hold | 3 | |
| Chat → Share a requested file | A paired member cancels selection, changes chats, declines a request and then shares one selected text file once. | chat-local-file-request | 1 | |
| Chat → Split side tabs | Split groups, move a live editor and keep unsaved work across layout changes. Check mobile and Hindi controls. | panel-tabs | 7 | related.png related-mobile.png |
| Chat → Trusted sites | Remember one approved HTTPS site for this workspace and login. Check subdomains and misleading addresses separately. | chat-trusted-sites | 4 | |
| Agents → Workspace instructions | Save, review and apply instructions as separate decisions. Keep edits through a stale revision and isolate folders across workspaces. | agent-workspace-rules | 5 | |
| Chat → Team members | Start with one agent, find a teammate by keyboard, review a removal and recover from roster changes. Keep the saved picture through a reload and verify removal. | channel-roster | 7 | |
| Chat → Personal alerts | Let a viewer override the default for a team and its discussions without changing another reader’s choice. | channel-alerts | 1 | |
| Chat → Shared project folders | Review canonical host paths and reject directory swaps, stale results and paired owners. Check cancellation, unavailable drives, roster changes, archiving and the narrow Hindi view. | channel-folders | 9 | |
| Chat → Review a channel request | Keep human posts private from AI. See why each agent was picked, confirm the recipients and recover the draft on a membership change. | chat-channel-routing | 7 | |
| Chat → Automatic team routing | Opt in as owner, inspect the lead’s choice and open each assigned task and its reply in English and Hindi. | chat-automatic-routing | 2 | |
| Chat → Address a teammate | Preserve a selected recipient through composition, saved drafts and retries. Stop when the person loses access. | chat-composer-tokens | 3 | |
| Chat → Combine instructions and tools | Restore the recipient, skill, file and tool account as one draft. Block stale references and preserve plain chat for restricted agents. | chat-composer-combined | 3 | |
| Settings → Privacy | Find earlier erasures by keyboard as owner. Check that a viewer cannot list or repair them. | legacy-erasure | 1 | |
| Work → Set aside quiet tasks | Opt in to a daily check and restore a quiet task in English and Hindi. | task-set-aside | 2 | |
| Chat → Review a side task | Decline a proposed task, reject an outdated approval and follow the result of an approved request back from a separate transcript. | chat-proposed-side-work | 3 | |
| Chat → Teammate replies | Keep a reaction separate from a completed reply. Read the exact image and file version and withhold both after revocation. | teammate-delivery | 2 | |
| Chat → Memory service | Review the exact turns and destination, share only selected messages, then clear the conversation and observe the service deletion request on loopback. | memory-service | 1 | |
| Chat → AI for delegated work | Change the next model and backup order without changing the parent chat. Follow a fallback and return in English and Hindi. | chat-model-work | 2 | |
| Search → Other workspaces | Choose where to search, open a matching message or file, preserve the draft and reject stale results or revoked access. | workspace-search | 5 | |
| Workflows → Repair a connection | Repair an approval answer, reconnect a Repeat and retain the original connection on an invalid drop. | workflow-connections | 5 | |
| Watching → Product availability | Choose a specific variant, see a local restock alert, restart and stop watching. | product-stock | 1 | |
| Watching → Check the shop address | A stock watch refuses an unsupported address without creating a watch or fetching the page. The packaged engine also refuses the simulated local shop. | product-stock-origin | 1 | |
| Routines → MCP events | Discover events on a local server, save a paused routine and review the event choice before activation in both languages. | mcp-event-routine | 2 | |
| Chat → Return a side result | Return an opted-in result in English and Hindi, leave private replies out, move a waiting message to a side chat and keep tab order after reopening. | chat-side-result | 4 | |
| Chat → Edit queued message | Save different wording in another window. The older window must retain its edit without overwriting or releasing the new one. | chat-queue-conflict | 2 | conflict.png |
| Agents → Computers | Reorder servers by mouse or keyboard. Verify unread counts and updated number keys after reload. Preserve drafts, personal shortcuts and reader restrictions. | agent-computers | 7 | numbered.png |
| Desktop → Switch computers | Keep drafts in separate windows. Retry with a changed grant, a closed window and a forgotten login. Check the Hindi fallback at 390 pixels. | computer-windows | 5 | |
| Chat → Another computer | Close the desktop before a local service records a sample. Crash the worker after confirmation, request the same action again and check the original conversation, one request and one receipt. | remote-continuation | 1 | recovered.png |
| Browser → Take over | Deny a reader, recover a lost frame and decline a request after restart. | browser-private | 4 | recovered.png |
| Browser → Share a tab in a side chat | Check saved, queued and private side chats. Share one tab with one chat. Change the parent into a team before sending and recover the draft. | browser-side-entry | 5 | side-busy.png main-busy.png side-picker.png side-mention.png side-result.png |
| Browser → Remember previous sites | Enable recall on one server, switch it off in Hindi and refuse a paired member in settings and through the engine. | browser-memory | 2 | |
| People → Personal and shared rooms | Reload and restart the local engine. Check access codes, two personal spaces and a shared task. One member reading the result must leave it unread for the other. | two-people | 12 | two-members.png shared-task.png one-left.png |
| Work → Overview | Open a finished task and its evidence. Change the task and check the overview again. | work-overview | 2 | proof.png |
| Content → Compare cuts | Annotate the longer ending and export the feedback without changing the clips. | content-compare | 1 | together.png |
| Content → Trim pauses | Check caption gaps against the source, keep a selected gap, inspect exported frames and caption timing, then undo and redo. Reject an outdated edit. | content-pause-cut | 2 | trimmed.mp4 |
| Content → Cut from words | Reorder passages, correct captions and inspect the exported media. | content-word-cut | 1 | cut.mp4 |
| Content → Campaign | Change one caption and date, play the clip and download the approved revision. | content-campaign-review | 2 | campaign-proofs.png campaign-review.png campaign-phone.png |
| Content → Costs | Compare saved estimates with recorded receipts and confirm the saved limit. This fixture does not place an order. | content-spend | 1 | costs.png receipt.png |
| Content → AI answer visibility | Import saved answers, compare competitor mentions, review disputed facts and export the evidence without querying a provider. | content-visibility | 2 | ai-visibility-1440.png ai-visibility-390.png |
| Content → SEO link review | Import real-format local files. Exclude existing body links, switch destinations, recover a missing label, try a broken sitemap and export only checked rows. No website requests. | content-links | 2 | link-review-1440.png link-review-390.png |
| Home → Start a chat | Preview the request in the selected workspace. Verify the attachment decision on a small screen. | first-choice | 2 | home-first.png chat-pricing-mobile.png |
| Chat → New task | Keep drafts independent across turns and at narrow widths. Reassign the job, verify the new attempt and check the old receipt. | chat-jobs | 6 | quick-start.png threads.png attempts.png hindi.png waiting.png |
| Chat → Review the reply | Leave a plan step open. A completion alert must give way to a review without retrying or exposing private notes. | agent-finish | 1 | finish-check.png |
| Inbox → Check now | Distinguish a Gmail chat link from inbox access. Resume incomplete setup, switch accounts and try to repeat a paused check. | gmail-sync | 5 | gmail-inbox.png gmail-gap.png gmail-checked.png gmail-pause-hi.png |
| Marketplace → Skill sets | Select part of a set, check existing installs and interrupt a receipt. Do not send the example or continue on an unresolved install. | market-sets | 4 | discover.png review-small.png |
| Marketplace → First task | Install an agent, save a draft with chosen tools, revoke its required skill and verify that the task waits for reviewed setup. | market-first-task | 2 | template-first-task.png template-first-task-hi.png |
| Content → Studio | Review the request before chat or campaign setup. Switch workspace or role and verify that a photo never travels silently. | content-studio-context | 3 | studio-review.png studio-campaign-phone.png |
| Content → Captions | Split at the playhead, introduce a competing edit, save in Hindi and compare real exported video with the preview. | content-caption-editor | 3 | captioned.mp4 compact.png conflict.png |
| Marketplace → Photo editor | Compare crops and final pixels, cancel a new edit, switch to a reader and try outdated tool links. | content-photo-editor | 4 | market-create.png photo-editor.png photo-phone-adjustments.png |
| Calendar → Check booking | Change the time and attendees, then cancel the provider event. Checking must never rebook. | calendar-check | 1 | booking-desktop.png booking-phone-hi.png |
| Job search → Interview calendar | Disconnect the calendar and recover on the original account. Keep a disputed interview out of the count. Verify the original confirmation, role limits and recovery on a fresh match. | careers-interview-calendar | 2 | calendar-recovery.png interview-mismatch.png interview-moved.png interview-phone-hi.png interview-viewer.png interview-restored-hi.png |
| Chat → Drop a file | Open two chats and a folder. Interleave slow and fast drops. A hidden pane, overlay or ambiguous location must never receive the file. | desktop-drop | 2 | split-drops.png |
| Chat → Approve direct mail | Check To, Cc and Bcc separately in English and Hindi. Change the mailbox or recipients and verify that earlier approval cannot send the message. | chat-gmail | 3 | direct.png connected.png |
| Inbox → Check Sent | Delay a Gmail response and change workspace. Confirm that an uncertain receipt keeps the draft and cannot cause a second send. | gmail-sent | 2 | sent-check.png sent-phone-hi.png |
| Content → Resume checks | Stop checks while a provider might still charge. Reload, change account and try to resume. No payment or new order should follow. | content-resume | 1 | paused-job.png changed-account.png |
| Content → Walkthrough | Delay a save and review only its saved version. Open the exported page and follow a room link. Recover unsaved edits after a conflict in another window. | content | 9 | walkthrough-spot.png walkthrough-page.png walkthrough-conflict-narrow.png |
| Home → Change a draft’s recipient | Keep text, selection and files while checking the recipient. Refuse stale edits and leave protected context, defaults and voice drafts with their own agents. | home-recipient | 8 | picker.png draft.png |
| Home → Daily updates | Set a daily limit and keep the existing draft with its original agent. Test snoozing, loss of owner access, a removed source and the daily limit after a restart. | home-primary | 6 | choose.png draft.png hindi-phone.png hindi-settings.png |
| Home → Voice mode | Change the primary agent from another window. The current voice session and saved follow-up stay with the original agent. If that agent disappears before the first turn, nothing goes to the lead. | voice-keyboard | 6 | voice-home-target.png |
| Home → Paused business | Send a message to the chosen agent while the workspace sleeps. Confirm the queue keeps it and the workspace stays paused until the owner switches it on. | asleep | 2 | asleep.png |
| Home → Background work | Inspect the reason a job failed, stop a different one, and clear the failure. Check keyboard access and labels in English and Hindi. | background | 2 | |
| Marketplace → Start with a skill set | Run two selected skills from a three-skill set. Change a skill version or access just before Send, then reload, review and retry. Verify one conversation and one delivery. | market-set-draft | 7 | ready.png draft.png rejected-revision.png rejected-access.png |
| Work → Hand off a task | Review an optional excerpt. Try a personal result in a shared task and a duplicate follow-up in two windows. Navigate back to the saved draft. | task-handoff | 5 | review.png reassign.png hindi-review.png links.png |
| Dashboards → Pending decisions | Resolve one elsewhere. Check that a viewer, an export, a snapshot and a presentation cannot see private decisions. | dashboard-decisions | 4 | queue.png detail.png tray.png hindi-review.png |
| Dashboards → Present figures | Show zero and a long negative figure. Switch to the saved grid and preserve manual positions. | dashboard-presentation | 3 | zero.png positioned.png pair.png grid.png |
| Dashboards → Read a report | Return newer figures before the page. Preserve the reader’s selection and scroll on identical content. Hide unverified changes. | dashboard-reports | 6 | review-report.png report-1280.png report-390.png |
| Reports → Inventory | Correct a weekly stock report, read both tabs on a phone and reopen the saved result. | dashboard-shop-report | 1 | stock-desktop.png stock-phone.png |
| Reports → Switch tabs | Correct invalid report content, keep the reading position across edits and discard a restricted report after revocation. | dashboard-report-tabs | 2 | |
| Reports → Start with a question | Check figures and sources for five reports. Revise a saved report, preserve estimates and keep a chat request unsent. | dashboard-report-starters | 8 | meeting-brief.png research-hi.png |
| Reports → Use an assistant’s findings | Review a finished request, edit the report and save. Change a source before saving and check that the owner must review it again. | dashboard-report-assistant | 5 | |
| Reports → Cite an Inbox message | Add dated evidence to a report. Review changed messages before saving and remove sources that no longer open. Check five sources on a narrow Hindi screen. | dashboard-report-inbox | 3 | |
| Inbox → Uncertain email | Try a rewritten Outlook identifier and an IMAP header match. Require exact evidence or an explicit owner decision. | inbox-sent | 2 | outlook-unknown.png outlook-confirmed-hi.png imap-review.png |
| Chat → Post to teammates | Change the readers of a draft while offline. Review who can read it and send a team post without starting a reply, even during another task. Reply with files and reject stale versions. | chat-team-post | 5 | team-post.png team-change.png team-post-hi.png |
| Chat → Download conversation | Preserve team posts and authors across pages in English and Hindi. Block export if an earlier message changes or disappears while preparing the file. | chat-record | 4 | |
| Chat → Review interrupted requests | After a restart, distinguish identical requests by their delivered and cancelled answers. Continue only with a review note and check that the replies were sent once. | chat-permission-recovery | 2 | |
| Agents → Request a portrait | Review the price and crop for the intended agent without losing a draft. Save the portrait explicitly. | agent-profile-portrait | 1 | |
| Money → Reverse a bank match | Review both payments and the reconciliation history after a restart. Confirm invoice balances and totals in English and Hindi. | bank-reversal | 2 | |
| Chat → Quote passages | Restore two selections and comments from a draft. Reopen originals after reload and keep a stale selection from being sent. | chat-multiple-quotes | 2 | |
| Chat → Private side chat | Reopen each branch at its own message and clear the branches with their parent. Check a narrow Hindi layout. | chat-message-sides | 2 | |
| Chat → Pause alerts | Mute, snooze and resume one chat independently as a member in English and Hindi. | chat-alert-pauses | 2 | |
| Sidebar → Named pins | Organize pinned agents and groups by keyboard or drag, then check that access changes remove the affected entries. | sidebar-pinned-sections | 3 | |
| Files → Agent results | Open saved results from different chats for the selected day. Refuse downloads after workspace or conversation access changes. | files-agent-results | 4 | |
| Files → Favourites | Return to starred files across workspaces. Remember closed groups and remove access when a login or workspace changes. | files-favourites | 6 | |
| Files → Browse and organise | Check workspace and agent access, move only the selected version and follow a recorded change to the reply. | server-file-journeys | 4 | |
| Settings → Remove a teammate | Review the affected devices and invitations in a shared workspace and require an up-to-date confirmation before removal. | team-removal | 1 | |
| Activity → Agent runs | Find a failed run by agent and local calendar day across a clock change. Page through tied timestamps. Check narrow Hindi filters and workspace access. | activity-runs | 2 | |
| Voice → Use an existing model | Cancel, try an invalid file and change workspaces before the picker returns. Never record during setup. Check Hindi setup and draft privacy at two narrow widths. The test simulates the native chooser. | voice-model | 7 | model-setup.png model-hi.png settings-hi.png typing-hi.png |
| Content → Preview a tour | Follow room links before saving. Compare the exported page offline. Change room before a picture arrives and try the software fallback. | content-tour | 4 | tile.png tour.png seam.png offline.png narrow-hi.png |
| Settings → AI sign-in | Review access before discovery. Test just the selected OpenCode model, keep business access off and reject a stale sign-in notice. | ai-programs | 13 | |
| Calendar → Attendance | Review calendar, series and individual choices. Recheck invitations on restart and refuse changed or cancelled visits, including Hindi consent and Week view. | calendar-attendance | 3 | |
| Calendar → Private reminders | Opt in to a read-only calendar. Move, cancel and remove invitations, then disconnect the source and check the Hindi opt-out. | calendar-reminders | 2 | |
| Connections → Legacy HTTP and SSE | Choose the older protocol explicitly and keep it selected when reopening the server settings in English and Hindi. | mcp-legacy-sse | 2 | |
| Marketplace → Browse a folder | Find an app locally, distinguish paths, inspect skipped files and change selection without transferring credentials. | plugin-folder | 6 | folder.png hi.png |
| Chat → Team | Set up a team, change who answers first and restore the conversation. Stop only one of two streaming agents and reload. | chat-team | 6 | team.png |
| Chat → Follow ongoing work | Distinguish an earlier edit, sign-in, timed retry and pending AI session. Change the model during a reply and check that each queued message runs once. | chat-progress-queue | 4 | |
| Chat → Unread messages | Return to the first unseen post in a long room. Preserve the other window’s reading position while the agent replies. | chat-catch-up | 6 | catch-up.png catch-up-hi.png long-catch-up.png |
| Chat → Compare | Compare selected offers, change weights and quote the result. The draft should remain unsent. | chat-compare | 6 | weighted.png beside.png expanded.png |
| Chat → Shared drafts | Switch accounts in one tab while editing a queued message. Keep the draft, edit and workspace private to their author. | chat-shared | 6 | people.png shared.png |
| Chat → Drafts | Reload attachments, interrupt an upload and recover a rejected message during a queue edit. Keep an uncertain delivery separate and never resubmit it. | chat-drafts | 7 | shelf.png quote.png |
| Chat → Correct a task | Correct the second of two simultaneous replies. Inspect each provider’s input and verify a correction reaches its recipient once. Hold unrelated items. After rejection, disconnect or interruption, restart, edit and resend once. | chat-queue-steer | 10 | queue.png member.png move.png priority.png |
| Browser → Read | Export a page without form values. Warn when the page is too large. | browser-reader | 2 | read.png reader-narrow.png |
| Home → Use computer | Start from Home, preserve the main draft and check the permission settings. | computer-home | 10 | computer-start.png computer-settings.png computer-narrow.png |
| Content → Provider options | Change the provider, check its supported inputs and request a quote without placing an order. | content-provider-options | 2 | video-quote.png |
| Chat → Forms and tables | Validate edits, filter rows, change a selection and quote the result without sending it. Reject stale, malformed and sensitive requests. | chat-generated-ui | 5 | form-beside.png table-selected.png hindi-narrow-form.png |
| Chat → Answer in one conversation | Submit a form, choose an option, dismiss and return to a private connection request. Reopen the conversation and check that the answer appears once and private values stay out of history. | chat-structured-answers | 3 | completed.png private-review.png |
| Chat → Interactive replies | Explore the data in a chart, inspect its source and render a diagram without loading remote content. | generated-replies | 13 | generated.png flow.png |
| Voice → Address an agent by name | Pause or resume a reply by voice and reject a renamed recipient. Check Hindi commands, muted input, background speech and failed playback. | voice-turns | 4 | |
| Voice → Interrupt | Simulate streaming speech, interrupt the reply and check that only the final transcript went to the agent. | voice-live | 1 | live-settings.png live-ready.png |
| Connections → Sign in | Reopen a known site without adding a second account. Inspect an unfamiliar address before opening it. | plugin-sign-in | 6 | waiting.png confirm.png |
| Workflows → Check before running | Review permissions, find a missing tool and verify the check leaves the workflow unchanged. | workflow-preflight | 2 | permissions.png fix.png |
| Routines → Run history | Follow a child question back to its scheduled occurrence. Recover from failure and check that the original request and owner are preserved. | routine-history | 5 | |
| Routines → Open a conversation | Check that background work stays out of Chat until opened from run history. | routine-thread | 1 | |
| Workflows → History | Follow a live run, filter its history and restore a workflow from the archive. | workflow-history | 1 | |
| Workflows → Insert a step | Drop onto a line, undo before the save returns and reopen. Cancel an ambiguous branch choice and verify that neither branch changed. | workflow-insertion | 4 | drop.png choose.png |
| Connections → Named accounts | Inspect tools under separate logins to the same local service. Remove one and confirm the other remains. | mcp-accounts | 1 | named-tools.png |
| Connections → Retry a check | Distinguish silence from an empty or blocked tool list. Keep retries on the selected account. | mcp-check-recovery | 3 | |
| Playbooks → First delivery | Move a customised setup into a second workspace. Keep its edits, exclude private records and require the new owner to approve delivery. | playbook | 2 | |
| Settings → Backups | Restore a backup and undo the restore on a temporary engine with an automatically assigned port. Verify data after each restart. | backups | 2 | |
| Marketplace → Apps | Search by task, recover from a failed check, choose an account and review the draft. Verify only the selected local tool runs on Send. | market-app-guide | 5 | review.png tools.png guide-hi.png |
| Marketplace → Browse by task | Widen an empty search to the whole marketplace without losing the query. Return to the original task and verify account-specific recommendations. | market-goals | 2 | payment.png |
| Marketplace → Discover | Search by outcome, preview the steps and inspect an available update without installing it. | market-discovery | 4 | gallery.png preview.png discover-dark.png |
| Marketplace → Share | Ask for revisions, share one release, then withdraw it without uninstalling other people’s copies. Check source details and plain-text file previews in Hindi. | market-sharing | 2 | review.png shared.png |
| Job search → Update the service | Interrupt review of an older installation, edit a workflow and review again. Keep the edit and withdraw obsolete questions and drafts. | job-service-upgrade | 1 | |
| Agents → Powers | Cancel an increase and retry. Preserve the cost limit until the owner approves removing it. | agent-powers | 1 | |
| Start → Program access | Ask again before connecting after cancellation, failure or disconnection in English and Hindi. | first-program-consent | 2 | |
| Agents → Personal alerts | Override the default for one reader, restore inheritance and close the editor after access is withdrawn. | agent-member-notification-preference | 3 | |
| Chat → Manage an agent | Reach saved permissions, folders and memory at both widths. Review removal and keep shared conversations. Check the member view after revocation. Check a local voice after reload and remove an email rule while the panel is open. | agent-settings-access | 5 | |
| Agents → Team queue | In English and Hindi, follow eligible team work through cancellation and back to zero while unread counts remain independent. | agent-channel-work | 2 | |
| Chat → Copy link | Open a saved server after reconnect, preserve an archived conversation, and refuse unknown or revoked access. | chat-share-links | 3 | |
| Settings → Client keys | Issue, rotate and revoke scoped keys, change the per-agent hourly limit and protect local owner controls. | client-keys | 3 | |
| Settings → Agent limit | Lower and reset a server cap across workspaces. Hide its controls from other people in Hindi. | server-agent-limit | 2 | |
| Agents → Email countdown | Stop an allowed agent email in chat. Let the next message reach a local mailbox exactly once and check both outcomes after reload. | agent-mail-countdown | 1 | |
| Chat → Member colours | Set and reset a personal colour across paired devices, check the sender and contrast in both themes and reject viewer edits in Hindi. | member-chat-colour | 2 | |
| Agents → Script and email access | Create and revoke a single-agent key, protect shared keys, review an exact address, cancel removal and require approval in English and Hindi. | agent-settings-policy | 2 | |
| Chat → Agent alerts | Use the keyboard to mute and restore notifications in English and Hindi. | agent-settings-notifications | 2 | |
| Chat → Agent picture | Choose who gets a generated portrait. Save the reviewed crop and discard it on loss of owner access. | chat-agent-portrait | 3 | |
| Chat → Tool names | Filter repeated calls by exact name without showing arguments. Keep the choice on the device. | chat-tool-names | 1 | trace.png steps.png |
| Chat → Live progress | Limit the live display and review the saved calls in English and Hindi. | chat-tool-progress | 2 | |
| Agents → Default browser | Choose an allowed profile, revoke it and prevent an unintended switch or a stale save. | agent-browser-default | 3 | browser-default-granted.png browser-default-missing-390.png |
| Agents → Copy | Review repeating checks, copy only the chosen ones paused and recheck after an edit elsewhere. | agent-copy | 6 | ready.png hi.png |
| Agents → Instructions | Import, edit and download instructions. Reject bad files and preserve competing edits. | agent-instructions | 2 | review.png |
| Agents → Memory limit | Limit new memories and keep earlier notes at both widths. | agent-memory-budget | 2 | memory-1280.png limit-390.png |
| Chat → Review agent edits | Inspect proposed changes, reject a stale proposal and recover a missing result without approving twice. | agent-profile-chat | 3 | |
| Agents → Review a picture | Crop a local photo up to 12 MiB. For changes requested in chat, accept workspace pictures up to 512 KiB and reject changed files. | agent-profile-workspace-picture | 5 | |
| Agents → Edit profile | Compare versions and prevent an outdated or unguarded edit from replacing newer details. | agent-profile-edit | 3 | compare.png |
| Agents → Transfer | Preview and import a restricted helper. Review and reimport a single exported agent. Reject ambiguous files. | agent-transfer | 2 | |
| Agents → Autonomy | Cancel and confirm independent sending before creation. Check defaults and preserve permissions when moving a peer. | agent-permission-consent | 1 | |
| Agents → Settings | Review changes to groups and defaults, stopping work and requiring approval before a plan runs. | agent-settings | 3 | |
| Agents → Notifications | Mute an agent while keeping its request available in the approval list. | agent-notifications | 3 | |
| Chat → Open an alert | Return to the original conversation and check access again. Keep private details out of browser notifications. | notice-routing | 2 | |
| Settings → Test alerts | Check sound, private previews and denied permissions on this device without reporting delivery to a phone. | device-notice-sounds | 3 | |
| Job search → Candidate | Inspect a vacancy’s source, withhold submission when the posting changes, decline a role, authorise an application and prepare for an interview with a fictional candidate. | careers | 10 | |
| Dashboards → Source records | Update a record while a filtered live table is open and check the result on a narrow screen. | dashboard-records | 2 | live-table.png mobile.png |
| Start → First connection | Check where a missing creative service takes the user. Verify a new customer appears in both lists. | first-day | 3 | |
| Chat → Model | Change models while other messages wait. Preserve existing work and the original model on its replies. | chat-model | 7 | pick.png next-model.png |
| Browser → Chrome panel | Install a test panel, pair a single workspace and review tab text. Disconnect the panel and test that old requests cannot reconnect. Keep separate profiles available. | chrome-panel | 3 | review.png reply.png |
| Browser → Site permissions | Change what an agent can do on a site from a live tab and then from its browser profile. Verify that both show the same rule. | browser-sites | 1 | |
| Browser → Clear one site | Cancel once, then confirm the exact site and selected profile. Verify that cancellation keeps the cookie and confirmation reloads the tab without it. | browser-site-reset | 1 | |
| Chat → Point to page elements | Select two controls, including one with a duplicate caption. Change the page or revoke access before sending. Keep the question and require a new selection. Review the selected text before adding it to a draft. | browser-elements | 5 | picker.png phone-hi.png |
| Files → App Studio | Create two projects and check chat separation. Try an interaction and restore a prior version. Block a stale edit and check a narrow Hindi layout. | app-studio | 5 | |
| Chat → Browser | Open a tab from a draft, watch it, take control and return it without sharing the page automatically. | chat-browser | 5 | watch.png picker-hi.png |
| Connections → Meeting credentials | Refuse a custom Recall endpoint before sending any credentials. The release check also rejects the exact development origin. | meeting-region | 1 | |
| Chat → Recover a meeting | Lose a join confirmation. Verify the participant before leaving and review a new visit only after the first departure is confirmed. | chat-meeting-recovery | 1 | |
| Chat → Online meetings | Select one of two simulated accounts, approve a join and edit a group reply. Reopen, avoid a duplicate and check that a partial transcript carries its warning into the download. | chat-meeting-online | 2 | meeting-consent.png meeting-edited.png |
| Connections → Microsoft Teams and Feishu / Lark | Check owner-only setup, direct chat selection, reviewed text and rejection after a newer message in English and Hindi. Use local callbacks and fixture messages without delivering a reply. | teams-lark | 4 | |
| Connections → WhatsApp linked device | Cancel, expire and replace a QR code. Import one direct chat, then include sent texts only with fresh consent. Review a direct reply with an exact file revision, then test a stop arriving before dispatch, duplicate handling and unlinking. Uses a local bridge stand-in. | whatsapp-device | 1 | |
| Inbox → Phone calls | Change a reviewed call and confirm the edited message once. Stop it. Reply on the line, drop a forgotten caller and reject stale approval. Test delayed hangup status and missing references. | phone | 3 | |
| Customers → Linked records | Follow agreements, leads and payments back to the original records. Check reversals, same-name customers, viewer access and a narrow Hindi screen. | customer-records | 6 | |
| Customers → Daily follow-ups | Check the source of an overdue promise. Copy an edited draft, complete the promise and check the prompt disappears without sending anything. Check the warning and two opposing drafts with 66 linked commitments. | customer-brief | 3 | customer-brief.png |
| Chat → Meeting notes | Review the local transcript before deciding what to share with a chat. | chat-meeting | 6 | review.png local.png |
| Start → Local counts | Try setup without consent. Enable counting, revoke it from another window, try a paired reader and inspect the diagnostics file for private data. | optional-usage | 5 | |
| Start → First offer | Upload a fictional résumé, inspect which facts reached the provider, challenge the research, revise and activate one plan, then recover its first offer after restarting. | resume-business | 1 | cv-source.png review-plan.png first-offer.png |
| Sidebar → Personal folders | Move people, channels and agents by keyboard or drag. Refuse cycles and a fourth level. Restore personal folder names after reload. Keep drafts separate and reject labels copied from another workspace. Submit a reviewed agent, edit the original and install the submitted version in another workspace. | sidebar-folders | 8 | |
| Home → My follow-ups | Compare matching record IDs across two local servers, change source preferences, revoke access, and check that two readers do not share choices or reveal mail in alerts. | home-follow-ups | 4 | |
| Chat → Side chats | Revise a queued model without touching the main or sibling chat. Check the actual provider after a rate limit and after recovery. Start a saved side chat with the selected agent in Hindi. | chat-model-side | 3 | two-queues.png actual-providers.png |
| Chat → Check AI program | Detect a new local program and its changed version, without connecting or sending a model request. | chat-model-program | 1 | |
| Chat → Reading position | Switch conversations with a partially visible message. Receive a reply and come back to the same line. Keep the new reply unread until the reader catches up. | chat-reading | 2 | |
| Agents → Files and terminal | Browse authorized folders, withdraw access and try copied links as a viewer. Open a shell explicitly, reconnect and close it without entering a command. | agent-files | 3 | |
| Dashboards → Correct a link | Follow a chart total to the changed link. Preview and restore its earlier value. Keep a concurrent change and refuse viewer writes. Show indirect conflicts without offering a guessed correction. | dashboard-record-links | 4 | |
| Dashboards → Live record pages | Filter workspace rows, inspect the source, refresh and page through a large group. Keep private rows out, reject a stale edit and prevent report tables from running scripts. | dashboard-pages | 6 | |
| Settings → Server access history | Read a join, rename a device, change its role and workspaces, and remove it. Search the original name and check that neither codes nor device tokens appear. | access-history | 1 | |
| Settings → Keyboard | Change and reuse shortcuts, restore defaults and reject conflicting or fixed combinations. Check keyboard feedback in Hindi. | settings-shortcuts | 5 | |
| Settings → Appearance | Preview, import and export six colours, change chat appearance separately, then update or remove a simulated desktop theme file. | palette | 4 | |

See [the product references](feature-sources.md) for the tasks behind these checks and what remains to be demonstrated.
| Chat → Separate discussions | Change the lead and readers of a group, remove an agent, check drafts and reopen only discussions that were open when the group closed. Set the work limit and continue a held handoff in Hindi. | chat-discussions | 5 | |
| Chat → Next question | Require consent and show an optional draft after leaving the chat. Verify dismissal survives refresh and accepting never sends it. | chat-next | 5 | suggestion.png |
| Chat → Scheduled research | Handle a missing skill, schedule a report and change AI after restart. Check the exact cited revision against a conflicting later edit. | scheduled-research | 1 | scheduled.png report.png missing-skill.png answer.png provenance.png |
| Chat → Resume a team | Interrupt one specialist, restore only the unfinished work and have a separate reviewer check the delivered bytes against their sources. | chat-team-recovery | 2 | together.png blocked.png delivery.png replies-hi.png |
| Chat → Invite to a meeting | Review a link without sending. Cancel a waiting guest, visit again and keep each visit’s transcript and private notes separate. | chat-meeting-invite | 2 | |
| Content → Research a campaign | Follow a brief and source footage through one local generation order, three approved exports and reconciliation against saved files and cost. | content-sourced-campaign | 1 | research.png quote.png print.png receipt.png proof-0.png proof-1.png proof-2.png |
| Workflows → Generate from chat | Edit a generated condition, restart and restore access to the waiting branch and check the completed branch was not repeated. | workflow-generation | 1 | waiting.png confirmed.png |
| Routines → Signed event | Keep the original filter live until an owner reviews the chat edit. Reject duplicates and stale proposals across restart and show the secret only once. | event-routine | 3 | edit.png review.png chat.png change.png |
| Inbox → Wait for a reply | Set a dated watch on a specific Gmail conversation, reopen it and cancel without sending anything. | inbox-reply-watch | 1 | |
| Home → Proactive stock check | Deliver an event three times across a restart. Verify one permitted action, receipt and notification. Check that declining leaves the ticket alone and approving sends one quote request. | proactive-stock | 2 | supplier-review.png supplier-approved.png |
| Dashboards → Ask in chat | Edit a metric in chat, compare updated figures with their records after restart and protect an existing Hindi draft. | dashboard-chat | 2 | daily.png referrals.png hindi.png |
| Careers → Candidate engagement | Check consent, evidence, job fit, approved CV handoff and the weekly report. Keep a reported application and an unverified receipt distinct from confirmation. | careers-engagement | 1 | confirmed.png weekly-report.png |
| Careers → Today | Confirm an interview, change who owes the next action, then pause. Check that the current reminder appears once in English and Hindi. | careers-today | 1 | |
| Money → Payments and invoices | Check a repeated manual receipt before counting it twice. Match the bank entry, issue the invoice PDF and check the selected buyer’s total. | money-documents | 15 | money-mac.png |
| Careers → Customer payment | Return to a candidate, recheck an unpaid link and reopen the confirmation after restart. Reject a short payment, a different currency and a replacement account. | careers-payments | 5 | provider-confirmed.png |
| Settings → Customer export | Save a named customer’s data, check the contents and exercise the same path in Hindi. | privacy-export | 2 | |
| Settings → Billing access | Delay an answer past expiry or disconnect. Remove an owner or reduce access and verify restored privileges do not revive old replies. | billing | 4 | |
| Settings → Experiments | Check that background reviews require a supported account and owner consent. Exclude a member from both the control and search results. | server-experiments | 4 | |
| Desktop → Mac menu | Check the active window, fixed menu entries, view-only restrictions and manual update policy using a simulated native menu. | mac-menu | 2 | |
| Settings → Verification email | Save from two windows. Refuse a delayed setup and a confirmation based on an old revision. | account-email | 1 | |
| Chat → Shared desktop window | Switch agents with drafts intact. Stop all work only after checking the active workspace and pending list. | agent-window | 10 | |
| Careers → Employer outreach | Check a candidate’s earlier approaches and record the exact reply code before approving an email, including when one mailbox serves both roles. Check the exact approved drafts, including a later step or a complete sequence. Reject stale wording and attachments on the selected drafts. | careers-employer-emails | 6 | |
| Meetings → Draft answers and notes | Review one addressed question and a summary from the local AI service. Keep the answer unsent and notes unchanged until the owner chooses to use them. | chat-meeting-drafts | 1 | |
| Chat → Microphone | Recover from silence and unrecognised speech, change the input and check that a cancelled recording stays private. | voice-hold | 10 | |
| Chat → Interrupted action | Lose the service response, restart twice and resolve the exact attempt in the original conversation. Check both decisions and count deliveries. | chat-lost-action | 2 | asked.png settled.png |
| Chat → Wait for a routine | Follow a scheduled result after restart. Check member and viewer access, late answers, private prompts and an agent waiting on a run. | routine-wait | 5 | person-wait.png agent-wait.png |
| Connections → Tool selection | Restrict a server to selected tools. Add a tool to its listing and verify the new tool stays blocked. | tool-selection | 1 | |
| Connections → GitHub device sign-in | Start from the preset, verify the sign-in address, abandon a code and retry. Keep the decision with the owner. | mcp-device | 1 | |
| Chat → Install a suggestion | Check the exact version, reject a changed offer and show just one card for a repeated recommendation. | chat-market | 2 | suggestion.png installed.png workflow.png |
| Chat → Context use | Check a measured limit, reuse and summary timing. Reading usage cannot send another prompt or invent a missing limit. | chat-usage | 2 | usage.png usage-mobile.png |
| Usage → AI plans | Keep account limits separate, show the reset in local time and retire an expired reading in English and Hindi. | usage-plans | 3 | plans.png |
| Chat → Shorten or reset history | Keep the transcript while resetting or summarizing a chat. Check that a standalone command runs when idle with or without a waiting prompt. Delete a chat during a reply. | direct-chat-lifecycle | 7 | |
| Chat → Stop a paid order | Check the estimate and outstanding charge warning. Require one delivery or failure notice in the original chat across two restarts. | chat-paid-media | 2 | pending.png delivery.png failure.png |
| Careers → Employer submission | Send once. Recover interrupted submissions from the employer journal, including a lost local receipt. Check the number of requests and the report. | careers-application-bridge | 3 | |
| Workflows → Recover edits | Lose the engine, edit from another window and restore an earlier version. Keep unsaved drafts private. Saving and restoring cannot publish or start a run. | workflow-autosave | 10 | |
| Chat → Switch provider after quota | Review the new provider and corrected request after restart. Keep private notes behind. Check that the completed booking was written once. | chat-quota-recovery | 1 | |
| Chat → Work record | Follow each assignment to its saved tool status, review and delivered file revision. Verify access, Hindi navigation and reopening after restart. | run-record | 1 | |
| Search → Commands | Find agents, channels, files, routines, pages and actions. Drop old results immediately on an account change. | command-search | 3 | |
| Chat → Forward and set backdrop | Review recipients and attachment revisions before forwarding. Change access, membership or a file before confirmation. Pin an image version locally, switch conversations and remove the file. | chat-message-menu | 5 | |
| Chat → Incoming calls | Simulate a call on two screens. Only the answering screen should open voice. Decline and expiry leave the microphone off. | incoming-agent-call | 2 | |
| Settings → Paired agent access | Give a paired device view, chat and management access to different agents. Check the owner's view and reload after granting, narrowing and removing access. | device-agent-access | 1 | |
| Desktop → Choose a Mac element | In a fixture, review an element and confirm that only Send makes the attached context part of the chat. | mac-element | 1 | |
| Chat → Compare products | Change quantities, restart the engine, find the source message, switch to Hindi and remove the final item. | chat-products | 1 | |
| Settings → Team integration policy | Pause and restore personal integrations from the saved team as its owner in English and Hindi. | team-integration-policy | 1 | |
| Settings → Viewer permissions | Check the owner, member and viewer views. Close the usage dialog with Escape while preserving read-only access. | members | 4 | |
| Dashboards → Share a chart report | Compare the protected page with its preview and verify all twelve chart types in a script-free offline export. | dashboard-client-charts | 1 | |
| Dashboards → Private reader notes | Sync notes and checkmarks for one reader across devices. Test conflicts, isolation from another reader and access expiry. | dashboard-reader-state | 2 | |
| Agents → Request changes | Open a draft for one agent, review a proposed profile change, and keep a newer edit if the request is stale. | agent-profile-request | 2 | |
| Chat → Presentation and links | Change how steps and actions appear, choose where links open, and regain control when private tabs are unavailable. Use the keyboard in English and Hindi at two widths. | chat-preferences | 8 | |
| Chat → Send key | Change the shortcut in another window. Reload settings and send two multiline drafts without sending a partial line. | chat-send-key | 1 | |
| Chat → Order | Reorder discussions across windows and bring an older unread conversation to the front without losing pinned items. | chat-order | 2 | |
| Inbox → Organize mail | Check the original account and folder before creating, renaming, moving or marking mail. Keep a lost response unconfirmed. | inbox-mail-organization | 5 | |
| Workflows → Edit tool input | Navigate to the nested input with the wrong type and correct it in the editor. | workflow-typed-tool-input | 1 | |
| Marketplace → Import skills | Review installed versions and proposed replacements. Keep agent access intact across selective pack imports, conflicts and recovery. | market-import-skill | 12 | |
| Workflows → Retry a failed step | Review changed inputs, block another attempt while a tool is active, and keep completed work when retrying nested loops after restart. | workflow-current-retry | 6 | |
| Workflows → Pause a branch | Publish a pause, check the skipped branch and completed sibling, then resume the branch without changing the earlier run. | workflow-branch-pause | 2 | |
| Sidebar → Copy an agent | Copy the selected ID from the keyboard menu. Review a duplicate in place and discard the review if the original was archived. | sidebar-agent-identity | 3 | |
| Chat → Discussion tabs | Reopen channel settings from a discussion, restore reports in the right tab and keep owner controls out of a member's copied link. | chat-detail-tabs | 4 | |
| Sidebar → Agent notifications | Mute one agent from the keyboard, recover a stale change and prevent a paired member from muting the agent. | sidebar-agent-notifications | 4 | |
| Chat → Private reply | Keep the original agent after changing the main roster. Edit a draft while waiting for a reply. | private-side-composer | 2 | |
| Agents → Remove an agent | Cancel removal, review changed work again and check that a replacement agent cannot inherit a retained instruction folder. | agent-removal | 2 | |
| Tools → MCP servers | Preview a local server, recover from startup failure and let an authorized member retry a remote check without changing sign-in or saved settings. | mcp-library | 7 | |
| Settings → AI accounts | Compare usage windows, enter a model by name, clear a key when switching services and control backup order. | ai-accounts | 5 | |
| Settings → Custom AI server | Discover models and test the saved protocol, replace a key, and refuse a failed request without trying a different protocol. | ai-protocol | 4 | |
| Start → Local model | Check the selected model before sending the first chat. | local-model | 1 | |
| Settings → Appearance | Change font and motion settings in English and Hindi and reload. Respect the computer’s motion preference. | appearance | 4 | |
| Settings → Reading comfort | Find and change code font, chat spacing and menu motion independently in English and Hindi. Restore the right choice after switching computers, reloading or going back. | reading-options | 6 | reading-options.png reading-hindi.png |
| Account → Export | Review workspace and diagnostic exports without downloading them. Try opening the same controls as a remote member or viewer. | account-menu-exports | 5 | |
| Chat → Archive task | Archive a chat task, find it and restore it in English and Hindi. | task-archive | 2 | |
| Dashboard → Board | Cancel a change, move a record by keyboard, undo it and reload. Check that hidden fields stay private. | dashboard-board | 2 | |
| Agents → One AI for every agent | Set a required model, check it inside a chat and remove the rule. | required-ai | 1 | |
| Dashboard → Discussion | Comment on a card, draft a revision, publish it separately and reject a change made against an older version. | dashboard-discussion | 2 | |
| Account → Year in review | Choose an anonymous card, preview a silent video, cancel export and verify a downloaded video in English and Hindi. Check the static fallback. | year-review | 4 | |
| Marketplace → Services | Review the address, sign-in site and required fields. Recover from a failed tool check and enforce the team policy before entering a key. | market-app-directory | 9 | |
| Agent → Shared table | Create a shared table, open it on a dashboard and preserve the active chat draft. | agent-tables | 2 | |
| Settings → Server appearance | Choose a separate appearance for each server and keep both choices on reload. | appearance-servers | 2 | |
| Chat → Select screen area | Check selection privacy before sending, cancel a draft and resolve shortcut conflicts with a local desktop bridge fixture. | chat-screen | 6 | |
| Dashboard → Lists | Place two agent lists on one page and change only the intended record and columns. | dashboard-list-bindings | 1 | |
| Dashboard → Revision | Retry a failed edit requested from a comment, choose the change to publish and inspect the revised page. | dashboard-page-revisions | 1 | |
| Dashboard → Installed pages | Review questions and notifications separately with a keyboard on a narrow screen. Refuse an update if the selected version changes. | desktop-launcher-upgrade | 1 | |
| Dashboard → Routine | Run the approved routine from its page, retry a lost response once and reject stale page actions. | dashboard-page-routine | 1 | |
| Inbox → Pair a sender | Issue and cancel a code for a direct sender and check that other senders and group chats stay separate. | inbox-sender-pairing | 3 | |
| Inbox → Voice note | Receive a synthetic Telegram voice note, transcribe it locally and retain the original when transcription fails. | inbox-voice | 1 | |
| Routines → Calendar | Download the schedule without private instructions. Replace and revoke a private subscription in both languages. | routine-calendar | 3 | |
| Routines → Script check | Read and approve the workspace file, enable the check, change its contents and withdraw approval in English and Hindi. | routine-script | 2 | |
| Routines → Repeating times | Preview several times, change one, remove a schedule and confirm the time zone in English and Hindi. | routine-multiple | 2 | |
| Settings → Open a control | Navigate by keyboard and follow setting links. Verify the active workspace, focus and restricted roles. | settings-links | 4 | |
| Settings → Search | Find a server panel by its keywords and check host-only and administrator options in both languages. | settings-server-search | 4 | |
| Settings → Open a server panel | Find the right section in either language. Keep the selected computer and workspace while going back. | settings-server-panels | 4 | |
| Team and tasks → Notes | Compare shared and private edits across members, keep device drafts separate and wait for a save before closing. | team-notes | 3 | |
| Work → Activity recap | Choose the dates and inspect activity visible to this reader across agents. | activity-recap | 2 | |
| Agents → Instruction history | Review and restore an earlier instruction version, including a concurrent edit. | agent-instruction-history | 4 | |
| Settings → Approval defaults | Override and rejoin the account policy from an individual workspace. | approval-defaults | 1 | |
| Chat → Shared memories | Edit, revoke and review room facts after the audience changes in English and Hindi. | channel-memory | 3 | |
| Chat → Import | Review saved transcripts, reject invalid material and open the local history. | chat-import | 7 | |
| Chat → Reconnect a tool | Reconnect the affected account and check that a later outage has its own prompt. | chat-mcp-reconnect | 1 | |
| Dashboard → Print | Recover after a print failure and paginate a long report in a local PDF. | dashboard-print | 2 | |
| Dashboard → Ask the author | Check the destination and reviewed figures before sending a question to its original chat. | dashboard-question | 2 | |
| Inbox → Telegram groups | Approve a member, decline a second and end access without sending a group reply. | inbox-telegram-groups | 1 | |
| Settings → Transfer agents | Preview the archive in another local instance before importing selected agents and settings. | instance-transfer | 1 | |
| Marketplace → Share agent | Review and install a template with selected skills and paused routines. | market-agent-sharing | 2 | |
| Chat → Review outgoing message | Decline a send and approve an edited draft without changing threads or accounts. | mcp-message-review | 2 | |
| Routines → Watch files | Review the files a routine watches and recover from an invalid selection. | routine-file-watch | 2 | |
| Connections → Team tools | Limit a team to selected tools and restore the original offer. | team-tool-policy | 1 | |
| Work → Tasks and side chats | Find tasks and side conversations together, then reopen the original item. | work-side-chats | 2 | |
| Kit → Catalogue | Find and reset sample states, correct invalid text, dismiss a dialog and return focus by keyboard. | kit-catalogue | 1 | |
| Settings → Team audit log | Download the team record as an owner and a single member’s actions as a paired reader. Keep unrelated workspaces private. | team-audit | 1 | |
| Dashboard → Page reviewers | Share from a reviewed revision. Reject stale grants and remove both live and historical views immediately when access ends. | dashboard-page-reviewers | 3 | |
| Chat → Mention a resource | Resolve groups, routines, workflows and apps. Revoke one before sending and keep the draft until the reference is removed. | chat-context-mentions | 2 | |
| Settings → Saved meetings | Reopen and delete a local recording after losing access to the chat. Check that another reader cannot use the recording. | recording-privacy | 2 | |
| Chat → Agent dock | Reopen the selected conversation and keep drafts separate. Check the masked screen, destination and reply before changing agents. | dock | 4 | |
| Dashboard → Live presentation | Refresh a live view, switch workspace and withdraw access to data while a viewer is reading. | dashboard-live | 4 | |
| Marketplace → Agent templates | Install the skills and paused schedule together, edit the installed agent and open it again without adding a duplicate routine. | market-template | 3 | |
| Workflows → Incoming messages | Receive a local inbox message, verify a single workflow starts and reopen the editor with its mailbox selected. | workflow-inbox | 1 | |
| Chat → Answer with a reaction | Cancel a suggested answer, confirm a different one and reload to verify the saved response in English and Hindi. | chat-question-reaction | 2 | |
| Chat → Automated updates | Change the treatment for each sender. Reopen the room and check ignored messages, flagged updates and grouped originals. | room-digest | 3 | |
| Agents → Import bot profiles | Review OpenBot and Rakazo profiles and Grok groups. Export a selected group, check name conflicts and confirm only the intended profiles. | agent-bot-import | 6 | |
| Skills → Teach | Start a lesson, reopen the pending proposal and cancel it without assigning a skill. | skill-teaching | 1 | |
| Settings → Server defaults | Change workspace defaults, reach the account limit and recover from a stale change in another window. | server-provisioning | 3 | |
| Settings → Pause workspace | Cancel once, then pause and reopen one workspace. Check another workspace still works and resume in both languages. | workspace-pause | 2 | |
| Chat → Restore team chat | Confirm the purpose, picture and each reader’s alerts survive archive and restore. | channel-lifecycle | 1 | |
| Chat → Private memories | Reopen a shared agent as a paired member, save then forget a private note, and check another reader cannot access it. | member-memory | 4 | |
| Chat → Pending questions | Answer two independently supplied forms during a running task in English and Hindi using local socket fixtures. | chat-pending-questions | 2 | |
| Chat → Reply titles | Check the title of a page, chart or poster in chat and in opted-in previews. | chat-rich-reply-titles | 3 | |
| Chat → Create a team | Give a team chat a purpose and picture when creating it. Recover from an invalid picture in Hindi. | channel-create | 2 | |
| Chat → First responder | Change the lead, reload, reply to the former lead and remove them. Check the recipient for each request. | channel-first-responder | 1 | |
| Settings → Git commit credit | Turn on optional credit for the server. Override the choice on one agent and restore inheritance. Check Hindi and reload. | commit-attribution | 2 | |
| Select API tools | Review the saved specification, then check that only the chosen OpenAPI operations and GraphQL queries are offered. | api-tools | 1 | |
| Review an API change | Decline the first request, allow the next once and check the uncertain receipt after a service error. | api-writes | 4 | |
| Review a standing permission | Compare the current and proposed rule, then change the saved rule before answering in each autonomy setting. | chat-permission-change | 4 | |
| Recall an old arrangement | Check the source of a disputed memory, settle it and search past notes in English and Hindi. | memory | 2 | |
| Manage model choices | Pin and hide models, reload and check that the changes stay in one workspace without switching its AI. | model-list | 1 | |
| Settings → Change model | Choose a specific model, keep the account selection and open its own usage in English and Hindi. | owner-model-change | 2 | |
| Settings → Chat defaults | Set the opening plan and summary timing, try an override and return to the server defaults in English and Hindi. | server-chat-defaults | 2 | |
| Manage routines across workspaces | Open another workspace’s routine without leaving the current window. Preserve a rename made on another device. | routine-server | 3 | |
| Follow a T3 task | Review a follow-up and verify that a change invalidates the old request. | t3-task-follow | 1 | |
| Connect a tool from chat | Keep credentials separate and grant access to one reviewed tool for the agent that requested it. | tool-access | 5 | |
| Chat → Two open questions | Answer one question, restart the local engine and finish the same task from its remaining question. | chat-live-questions | 1 | |
| Settings → Reviewers | Try a backup reviewer, an explicit request for human review and an exhausted list. Check which changes require the owner. | automatic-review | 3 | |
| Settings → Review accounts in a packaged app | Supply the development review port to both builds. Only the development engine may replace the provider list. Neither list request may contact that port. | review-fixture-boundary | 1 | |
| Meetings → Local speech readiness | A simulated recognizer can stand in for a missing speech model only during development. The packaged engine must keep showing what is missing. | local-speech-boundary | 1 | |
| Routines → Daily task review | Choose the agent, review only stale work and keep the check paused on restart. Repeat in Hindi. | daily-task-review | 2 | |
| Apps → Repair a local tool server | Check the replacement program and its digest. Keep its tools unavailable while the owner reviews the change. | mcp-program-repair | 1 | |
| Apps → Review a web plugin | Review the proposed tools on a wide or narrow screen. Check cancellation, local programs and member restrictions. | plugin-file | 4 | |
| Chat → Choose members | Pair two fictional members. Keep the selection after restart and recover when a selected member loses access. | channel-members | 2 | |
| Settings → Change agent access | Reduce a paired reader’s access while two tabs are open. Remove access, check both tabs and restore the grant. | agent-access-changes | 1 | |
| Desktop → Window history | Navigate folders and settings in separate windows. Test simulated side buttons, a reload and a preceding external origin. | desktop-history | 2 | |
| Chat → Background tasks | Delegate work, finish the main reply and another turn, then find the same teammate task. | background-delegate | 1 | |
| Customers → Leads | Record, filter and clear a lead source. Change tags and former status while a second editor holds a stale draft. Keep an unsaved commitment through the change and review it in both languages. | customers-add | 5 | |
| Routines → Track changes | Check a list in English and Hindi. Ignore untracked edits and record a nonmatching change before the item qualifies again. | routine-tracking | 3 | |
| Agents → Skills | Remove the last assigned skill, change defaults and handle a late read without expanding access. | skill-access | 4 | |
| Chat → Provider helpers | Inspect reported helper progress, reopen the conversation and distinguish private inputs from ordinary step labels. | chat-provider-help | 1 | |
| Chat → Follow helpers | Watch two helpers with the same role report different actions and failures. Reopen the pane while the answer is still arriving. | chat-provider-help-live | 6 | |
| Customers → Convert a lead | Review a qualified lead, recover from a concurrent change and reopen the linked customer after restart in English and Hindi. | lead-conversion | 2 | |
| Dashboards → Update an existing link | Review all pages, publish the chosen revision at the same URL and check its existing protection. Pause layout updates when text changes, then roll back the shared copy. | dashboard-share-update | 2 | |
| Connections → Answer a tool | Choose reviewed form values once and keep them out of chat. Check titled choices and empty selections in Hindi. | mcp-forms | 3 | |
| Dashboard → Edit a chart | Create a chart, reload and edit the original card. Keep a Hindi draft when another editor saves. | dashboard-chart-editor | 2 | |
| Dashboard → Follow a chart from chat | Inspect all twelve chart types in English and Hindi at desktop and phone widths. Reopen the dashboard, inspect the data and return to the original reply. | dashboard-owner-charts | 4 | reply.png dashboard.png chat-hint.png dashboard-hint.png |
| Chat → Work with results | Search, select and quote rows without sending a message or executing instructions embedded in the results. | chat-tool-table | 1 | |
| Computer → Hand back control | Require a current review before handing control back. Both languages use a simulated desktop. | computer-hand-back-reaction | 2 | |
| Market → Open a public preview | Check the guest summary and the app handoff, then revoke the link and retry both paths. | market-public-preview | 2 | |
| Workspaces → Add on a paired computer | Create a workspace on a known host while keeping the current one open. Reopen it after restart and refuse a member in Hindi. | workspace-elsewhere | 2 | elsewhere.png reopened.png |
| Permissions → Shared spending | Check precise currency amounts in two workspaces. Refuse stale changes and keep limits away from paired devices. | spending-limit | 2 | |
| Permissions → Concurrent spending reviews | Settle a pending receipt between reviews. Remove a paired owner and archive an open workspace. | spending-limit-change | 2 | |
| Settings → Local scripts | Turn off local scripts, enable one agent, restart and return to the server setting in Hindi. | script-defaults | 1 | |
| Team → Delegate access | Give a member admin access to a shared workspace. End it while the Hindi history view is open and verify it stays closed after reload. Check that a manager can reduce access only on the selected devices. | team-admin | 2 | team-history-hi.png |
| Team → Owner devices | Review paired owners, cancel, handle a changed list and end only the selected access from the host. | team-owner-access | 1 | |
| Mail → Member review | Grant and remove one device’s ability to review waiting mail without sending it. | member-mail-permission | 1 | |
| Chat → Teach a task | Keep the existing draft, discard a lesson safely or save an unpublished manual workflow after review. | teach-task | 7 | |
| App Studio → Share a snapshot | Share saved display values behind a passcode, review an update, stop the link and check expiry. | app-studio-sharing | 1 | |
| Settings → Memory review model | Confirm the model and spending limit, check access after restart and turn off automatic review. | memory-review-ai | 1 | |
| Inbox → Slack channel routing | Change the default bot and confirm that pinned channels and individual threads keep their own choices. | inbox-slack-channel | 1 | |
| Workflows → Move a workflow | Export by folder and reselect the receiving mailbox before publishing. | workflow-file | 3 | |
| Settings → Google apps | Check each account and open the chosen connection without sending a request. | google-apps | 3 | |
| Settings → Who receives AI work | Check independent choices for reviews, agents and check-ins without calling AI. | ai-permission-review | 1 | |
| Chat → Waiting on teammates | Restart while an AI limit holds a teammate. Keep their name visible. | delegated-wait | 1 | |
| Chat → Clear conversation | Clear with and without a chosen memory review. | clear-review | 2 | |
| Settings → Diagnostics | Review daily usage, open a redacted draft without sending and check that a viewer cannot read owner information. | support-diagnostics | 2 | |
| Apps → Open a desktop link | Inspect a package, recover from a withdrawn preview and verify that opening a link installs nothing. | market-desktop-link | 4 | |
| Workflows → Choose AI for one step | Review and publish a scheduled step without changing the agent or sending a prompt. | workflow-step-ai | 1 | |
| Workflows → Media cost before a run | Compare known, free and unknown estimates after reopening in English and Hindi. No generation, approval or charge. | workflow-media-cost | 2 | |
| Workflows → Decline a media order | Review repeated steps, estimated credits and charges separately. Decline the first order and check that the later steps stay stopped. | workflow-credit-review | 1 | |
| Chat → Review multiple exports | Review one export at a time. Skip unreadable files, cancel, reload and reject duplicates in English and Hindi. | history-import-queue | 3 | |
| Privacy → Daily machine usage | Inspect seven days of checks after restart. Deny a viewer and exclude the data from the support export. | resource-days | 1 | |
| Workflows → Agent edits | Review changed steps and recover a draft after someone else saves first. | workflow-agent-edits | 2 | |
| Workflows → Preview a proposal | Change a starter, inspect known prices and recover an unsaved proposal in Hindi without activating or spending. | workflow-proposals | 4 | |
| Settings → Signed update review | Recheck the selected version and wait for work to finish. Test restart with a simulated desktop bridge. Check that Nix installations offer instructions offline. | desktop-updates | 8 | |
| AI → Refresh usage | Ask a local Codex program for changed limits without making a model request. | codex-limits-refresh | 1 | |
| Desktop → Activity strip | Choose computers, change size, enable trackpad feedback and hide the strip. Remove a login, disconnect a computer and check viewer limits with a simulated native bridge. | activity-strip | 10 | |
| Agents → Fresh context | Check the server default, an individual choice and inheritance across reloads in English and Hindi. | agent-started-chats | 2 | |
| Servers → Separate logins | Pair two members on one local server, keep drafts apart and remove a revoked login without losing the other. | server-logins | 1 | |
| Marketplace → Review installed parts | Reject stale skill and routine selections. Enable an installed skill and a paused routine separately. | market-agent-parts | 2 | |
| Chat → Read a CV | Check that the first read uses the uploaded PDF, preserve the owner’s correction and reopen both replies without another read or a payment prompt. | chat-income-pdf | 1 | pdf-conversation.png |
| Chat → Plan before acting | Change direction during pay research. Keep the current job, ask for an international freelance plan and create an offer only after the owner requests a draft. | chat-income-steer | 1 | |
| Home → Return to work | Reopen a pending decision, retry a failed briefing and keep a Hindi CV draft unsent on wide and narrow screens. | home-return | 4 | decisions.png briefing.png first-hi-360.png first-hi-1440.png |
| Chat → Inspect an order | Read one reply’s evidence in light and dark modes and return to an unsent draft without losing the order details. | owner-chat-desktop | 1 | owner-mac-light.png owner-mac-tools.png owner-mac-dark.png |
| Chat → Reading in side tabs | Move between two agents using the keyboard. Check the same visible messages and offsets after new replies arrive and keep unread counts and drafts separate. | chat-tab-reading | 1 | |
| Chat → Work limit | Stop repeated tool calls at the limit and extend just this run. Check the count and confirm that earlier reads were not repeated. | work-budget | 1 | |
| Sidebar → Manage an agent | Edit, hide, restore and review removal beside an unrelated draft. Change roles or workspaces mid-review and prevent a stale action. | sidebar-agent-management | 8 | |
| Chat → Send one file revision | Pause after a save. Verify both windows wait for the reply, download the agreed bytes after replacement and restart, then revoke access. Stop a second reply before delivery. | chat-delivery-windows | 2 | |
| Sidebar → Hide an active agent | Keep authorized replies, saved routines, channel messages and assigned MCP work moving while the agent is hidden. Check that file access does not expand. | hidden-agent-work | 6 | |
| Chat → Delivery preferences | Choose a shared queue default, restart and verify the next message waits in another workspace without changing the agent. | server-delivery | 1 | |
| Mail → Connect and review | Correct a refused sign-in, check incoming and outgoing mail without sending and refuse a changed attachment. | mail-setup | 4 | |
| Workflows → Confirm a lost reply | Restart after an interrupted write. Confirm what happened and retry only the failed pass of the generated workflow. | workflow-generated-recovery | 1 | |
| App Studio → Share one revision | Repair a draft, interact with the reviewed private version, restore and republish through the same link, then revoke access. | app-studio-interactive | 1 | |
| Marketplace → Recover an install | Repair a rejected key, allow one tool and remove the local package in English and Hindi. | market-local-recovery | 2 | |
| Inbox → Reconnect chat accounts | Reopen two local bots. Confirm a late refusal from an old connection cannot disconnect its replacement. | inbox-bot-restart | 4 | |
| Chat → Teammate | Review an assignment without sending it. Retry and check a second owner cannot create a duplicate. | chat-teammate | 4 | suggestion.png review.png review-phone.png |
| Agents → Access | Revoke access while a second window has an old review open. Check that an earlier suggestion cannot restore it. | profile-parity-proof | 5 | |
| Chat → Upload | Lose an upload receipt, retry and check that the numbered file and unsent text survive. | chat-uploads | 4 | retry.png retry-phone.png in-progress.png |
| Chat → Message actions | Cancel a long press, check the selected reply and reach the same actions by keyboard. | chat-touch-actions | 4 | |
| Chat → Decisions | Reopen a stale file review alongside a separate question and give a private tab back only when ready. | decision-parity-proof | 2 | |
| Chat → Recover an answer | Lose a question or answer, reopen a conflict and make sure a permanent grant still requires review. | decision-card-recovery | 5 | |
| Browser → Location | Revoke a reviewed request, switch sites and let the actual consent timer expire on a paired desktop. | browser-location | 7 | |
| Tools → Installed apps | Change an installation from another window and check who can assign or remove each copy. | market-workspace | 6 | |
| Mail → Setup and attachments | Recover from an empty lookup without submitting and search an invoice without opening a link. | mail-owner-proof | 2 | |
| Mail → Read an attachment and resume a reply | Inspect a spreadsheet, switch mailboxes and return to the correct unsaved text, copies and file. | inbox-mail-inspection | 1 | |
| Inbox → Mailbox drafts | Keep autosave local. Review the mailbox copy with its files, reopen it after restart and refuse to replace or discard a changed draft. Treat lost confirmation as unresolved. | inbox-mailbox-draft | 4 | first-review.png saved.png after-restart.png replace-review.png discard-review.png lost-confirmation.png unconfirmed-after-restart.png stale-discard.png |
| Inbox → Local drafts | Switch drafts and reopen the conversation after a restart. Keep file and Cc choices separate. Recheck changes made in another window before replacing a mailbox copy. | inbox-local-drafts | 2 | local-drafts-narrow.png local-drafts-hindi.png |
| Mail → Find settings | Check the domain disclosure in both languages. Ignore late results and preserve manual settings after a failed lookup. | mail-lookup | 2 | |
| Work → Publish changes | Save narrower filters from another window before a delayed switch takes effect. | webhook-publish | 1 | |
| Workflows → Schedule | Change the start time with a review open, check clock changes and look up a skipped run. | workflow-schedule | 4 | clock.png |
| Routines → Week | Inspect a week by keyboard. Move only the reviewed schedules and return to today. | routine-week | 4 | week.png phone.png |
| Settings → Personal programs | Sign in again during a grant and verify that business access still requires a fresh decision. | personal-program | 3 | |
| Chat → Compare files | Compare two revisions in a narrow window, return to the original message and keep the draft. | deliverables-owner-proof | 1 | comparison-narrow.png |
| Content → Review a cut | Compare price corrections before export and check the real subtitle file against the saved words. | content-owner-proof | 1 | compare.png handoff.png comparison-hi.png |
| Chat → Separate window | Try both the system close request and the app button during a storage failure. Recover the draft, close the window and resume on the desk. | agent-window-lifecycle | 2 | |
| Workflows → Review edits | Locate the saved changes and check media prices without running the workflow. | workflow-owner-proof | 1 | agent-save.png media-prices.png |
| Routines → Account limit | Keep the next scheduled time when skipping an account limit. Restart and verify the separate catch-up setting in English and Hindi. | routine-limits | 3 | limits-hi.png limits-en.png |
| Routines → Restart | Leave two schedules offline, restart after missed slots and ensure each follows its own catch-up rule. | routine-downtime-proof | 3 | |
| Chat → Lost reply | Interrupt an answer and check the recovery notice and the next action. | chat | 1 | |
| Money → Allowances | Review paid media limits separately from spending and watch the remaining allowance change. | spending-owner-proof | 1 | |
| Files → Business switch | Use the same customer name and filename twice. Reopen each business with its own versions and drafts. | business-draft-return | 1 | |

## Repeat locally

Run from the repository root with dependencies and the media tools installed. Set `CHAUSAR_BIN` and `CHAUSAR_UI` to the engine and built screens from the same revision. Use a fresh results directory. The test harness supplies local workspaces, invented data and a scripted AI. Use a Mac for the managed program checks. Allow six minutes for the [location checks](../verification/browser-location.md) to exercise real expiry times.

```sh
out=$(mktemp -d)
export CHAUSAR_LOCATION_EXPIRY=1
export PLAYWRIGHT_JSON_OUTPUT_NAME="$out/results.json"
node scripts/check-outcomes.mjs --files | tr ' ' '\n' > "$out/tests"
(cd ui && node_modules/.bin/playwright test --reporter=list,json --output "$out/files" --test-list "$out/tests")
node scripts/check-outcomes.mjs "$out/results.json" "$out/files"
node scripts/check-outcomes.mjs --references --markdown "$out/results.json" "$out/files" > "$out/references.md"
node scripts/check-outcomes.mjs --scenarios --markdown "$out/results.json" "$out/files" > "$out/scenarios.md"
```

Use the development engine for these desktop outcomes. Run the entire Playwright suite separately before a release. The simulated meeting participant, AI reviewer, local shop and speech outage rely on development-only settings. The packaged engine must refuse each simulation. To verify this, keep the packaged interface in `CHAUSAR_UI` and set `CHAUSAR_BIN` to the bundled engine. From the UI directory run the following checks separately.

```sh
CHAUSAR_TEST_RELEASE=1 node_modules/.bin/playwright test meeting-region.spec.ts review-fixture-boundary.spec.ts product-stock-origin.spec.ts local-speech-boundary.spec.ts
```

These checks must leave the local test services untouched. With the packaged engine, its bundled Whisper executable, `VOICE_LOCAL_MODEL` and a synthetic Friday report recording in `MEETING_SAMPLE`, also run `CHAUSAR_TEST_RELEASE=1 node_modules/.bin/playwright test chat-meeting-packaged.spec.ts` from the UI directory. This separate test drops a completed transcription reply, reloads and checks the exact audio that is recovered. Keep the packaged engine results separate from checks with simulated providers.

Use `node scripts/check-outcomes.mjs --files` to list just the test files above. For a release, check the whole suite. Ask someone else to break each new promise with a change of account, a late response, a restart or a cancellation. Record the failing case before changing the product. Keep real-provider checks, OS permissions, signed distribution and commercial outcomes separate. No automated local result establishes those.

This practice draws on [Lauren Tan’s verification example](https://github.com/poteto/verification-skill-example) and [the Codez summary](https://x.com/0xCodez/status/2136936459206623630). The tests and evidence here are Chausar’s own.
