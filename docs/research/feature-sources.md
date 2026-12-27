# What the references mean for Chausar

Start with the task a person should be able to finish. Each check below names one or more local tests in [the desktop checklist](outcomes.md). The last column sets a higher bar or identifies an edge case worth testing. A passing local example only proves the behaviour it exercises. Use the [desktop comparison](desktop-comparison.md) for individual OpenBot and Rakazo findings.

Run `node scripts/check-outcomes.mjs --references --files` from the repository root to get the test selection. Use the same `--references` flag before the report and output paths when checking that selection. The regular check includes every workflow. Both commands reject a source whose local check is missing. A reference can inspire several features, and the named check is a starting point.

## Product links

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [OpenBot original repository](https://github.com/nightly-labs/openbot) | Bring an agent into a group, select who answers first and continue the conversation. | chat-team, chat-queue-steer, chat-channel-routing, chat-side-result, panel-tabs, agent-workspace-rules, sidebar-agents, agent-navigation, agent-attention, side-chat, chat-controls, chat-discussions, chat-message-menu, command-search, find-here | Check role changes while an answer is in progress. |
| [OpenBot templates](https://open.bot/templates) | Inspect an agent’s work and tools before installing it. | market-discovery, market-app-guide | Complete a first task after setup with only the selected tools. |
| [OpenBot interactive replies](https://x.com/0penBot/status/2127741915059589159) | Explore a chart or form and send a considered reply from chat. | generated-replies, chat-generated-ui, chat-reply-protocol | Check that a real provider can create the requested fields and revise them after a reply. |
| [Running agents in production](https://x.com/mardehaym/status/2130913771908694346) | Enforce a limited grant across concurrent work and check one receipt after a permitted retry on a local worker. | approval-window, remote-continuation, proactive-stock | Reconcile cost, retries and outcomes across isolated workers. |
| [LangChain persistent agents](https://x.com/LangChain/status/2130360468778999901) | Inspect a stopped task and reopen a chat after a local worker restart. | chat-jobs, remote-continuation, chat-team-recovery | Recover when the service acted but its reply was lost. |
| [Muse tools and skills](https://x.com/HYhongyu8/status/2131232002020102507) | Select and review a combination of research, editing or design skills. | market-sets | Run each installed tool against its promised output. A listed tool may still need setup. |
| [Hermes Marketplace](https://hermesagent.com/marketplace) | Give an agent a specific set of skills for its next task. | market-set-draft | Confirm each tool works after a dependency changes. |
| [Rerun](https://rerun.build) | Catch up with a team from the first unread item. | chat-catch-up, chat-discussions | Review the right task across several busy teams and devices. |
| [Ether](https://www.ether.dev/intro/) | Move a customised playbook and check what travels with it. | market-sharing, playbook | Check private data and access when moving across organisations. |
| [NVIDIA auto-ontology](https://github.com/NVIDIA/auto-ontology) | Trace a dashboard number to changes in its business records. | dashboard-records, dashboard-record-links | Correct indirect or multi-value links at their source. The preview handles one direct link. |
| [Customer relationships](https://x.com/anandv2409/status/2122374256952741988) | Find a customer immediately after adding them and follow their history. | first-day, customer-brief, customer-records | Resolve changed links or a reassigned payment while two owners are working. |
| [Firecrawl job tools](https://alexandria.firecrawl.dev/go/jobtools) | Match a candidate to a role and recover a confirmed submission from the employer’s journal. | careers, careers-application-bridge | Trace a new vacancy to its source, deduplicate it and honour a change of mind. |
| [Atria](https://tryatria.com) | Use locally supplied creative research in a reviewed campaign. | content-provider-options, content-sourced-campaign | Verify live research results, provenance and reuse permissions. |
| [Benson](https://www.usebenson.com) | Interrupt a spoken answer without losing the intended recipient. | voice-live, voice-turns | Check speech on a real device and across agent changes. |
| [NVIDIA NOCA](https://docs.nvidia.com/noca/docs/overview) | Select the target computer explicitly for a task. | agent-computers | Ensure a host can see, decline and stop a remote session. |
| [Hafez desktop tasks](https://x.com/a_hafez12/status/2136872987408183405) | Start a computer task without losing the conversation or changing permissions. | computer-home | Check takeover on another machine with a separate identity. |
| [Riley Brown](https://x.com/rileybrown/status/2137069986057175453) | Pick the right model and keep a record of which one answered. | chat-model | Recheck model access after a change of account or plan. |
| [Yahia’s browser example](https://x.com/mynameisyahia/status/2136600493916889221) | Read page text and return to the interactive tab. | browser-reader, browser-elements, chrome-panel | Verify selection on sites with nested frames and shadow roots. Embedded frames stay outside the picker. |
| [Omar’s workflow example](https://x.com/omarships/status/2136969224690217046) | See completed work, who handled it and the evidence behind it. | work-overview, run-record | Distinguish a finished task from independently reviewed work. |
| [Codez on verification](https://x.com/0xcodez/status/2136936459206623630) | Inspect a claim before accepting a result. | agent-finish, chat-deliverable | Change the inputs, cancel or interrupt the task, then repeat the check. |
| [Ryan Darani on search](https://x.com/searchforryan/status/2136773531077599253) | Choose a destination and review suggested internal links. | content-links | Inspect relevance and placement before applying edits. |
| [OpenAEO](https://x.com/spreadjam/status/2127504549909078019) | Explain which customer questions need better evidence. | content-visibility | Check a second collection period against the same questions and distinguish sampling changes from real differences. |
| [OpenRustBot](https://github.com/esmworks/openrustbot) | Review opportunities by urgency and income, then inspect their source. | home-work-review | Verify each proposed action resolves a real finding without duplicating work. |
| [Jeff Yu’s agent harness reading list](https://x.com/jeffyuchang/status/2135003463545192909) | Pause at a quota limit, inspect the work already done and pick up only the unfinished assignments. | chat-model-side, chat-team-recovery, chat-lost-action, chat-quota-recovery, run-record | Combine a provider change with a crash after an outside action. Check the receipt before any retry. |

## Additional links from the build directive

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [OpenBot source](https://github.com/openbot-hub/openbot) | Take over a browser tab, preview a project and review a reply in a linked phone chat. | chat-browser, browser-elements, browser-sites, chrome-panel, browser-site-reset, app-studio, whatsapp-device, chat-gmail, agent-window, sidebar-folders, settings-shortcuts | Check a real linked device and review access after changing projects. |
| [OpenBot product](https://open.bot) | Preview the first request, choose a specialist and review a scheduling conflict from chat. | first-choice, first-start, provider-discovery, specialists, home-arrival, resume-business | Check time to first useful result for a new user. |
| [Hermes Agent](https://github.com/NousResearch/hermes-agent) | Schedule work and identify which run produced a result. | workflow-history, routine-history, routine-thread, check-in-ai, scheduled-research | Recheck a missed run after physical sleep and a time zone change. |
| [Codex](https://github.com/openai/codex) | Steer a turn without releasing queued work and recover the same chat after a worker crash interrupts a simulated model response. | chat-queue-steer, remote-continuation | Verify recovery with a live Codex session. |
| [T3 Code](https://github.com/pingdotgg/t3code) | Recover drafts and attachments after switching conversations. | chat-drafts, chat-shared, chat-controls, home-recipient, chat-file-previews | Recheck competing windows, uploads and account boundaries. |
| [n8n](https://github.com/n8n-io/n8n) | Generate a workflow, edit a condition and resume one waiting branch. | workflow-insertion, workflow-preflight, workflow-generation, workflow-autosave | Reconcile a remote action when the provider loses its acknowledgement. |

## Related examples and named products

These are supporting references from earlier research. The first two sections keep the 24 shared links and six directive links separate. The local tool checks use substitutes and do not establish live support for a named service. Wonderful OS also informed the dashboard questions below.

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [Rakazo](https://github.com/elie222/rakazo) | Work with a team, take meeting notes and switch computers. | chat-team, invitation, account-access, chat-meeting, chat-meeting-online, chat-meeting-recovery, chat-meeting-drafts, voice-hold, meeting-region, phone, agent-computers, mcp-accounts, chat-exclude-image, routine-dates, chat-meeting-invite | Separate meeting attendance from note taking, telephony from in-app calls and viewing a computer from controlling it. |
| [Benson source](https://github.com/kenveroworks/benson) | Address a spoken request to one agent and interrupt playback. | voice-turns, voice-keyboard | Verify microphone echo, side conversations and reconnects with real hardware. |
| [Blood Browser](https://github.com/context-dot-dev/blood-browser) | Read the current page and return control to its owner. | browser-reader, chat-browser | Test a changed frame, private form fields and cancellation during navigation. |
| [Hafez’s examples](https://x.com/a_hafez12/status/2137017775830839491) | Move between an assistant conversation and the browser it is using. | chat-browser, computer-home | Confirm an expired session cannot keep controlling the browser. |
| [OpenFactory](https://github.com/AgentlyLabs/openfactory) | Assign work and inspect a delivered file. | task-handoff, chat-deliverable, chat-file-previews | Fail one team member and verify recovery produces a single approved revision. |
| [Independent verification](https://github.com/poteto/verification-skill-example) | Check a completion claim against a deliverable. | agent-finish, chat-deliverable | Repeat the verification after changing the source while the review is underway. |
| [OpenRustBot’s work finder](https://github.com/esmworks/openrustbot/blob/c1247a9ff1e20a1a06c36666dc3fc4316578aa3b/crates/server/src/work_finder.rs) | Check an incoming event and a duplicate across a restart. | home-primary, home-work-review, proactive-stock | Verify delivery on native desktops and recovery from missing confirmations. |
| [DecisionX](https://www.decisionx.ai/) | Understand a figure, review a decision and inspect the source records. | dashboard-decisions, dashboard-records, dashboard-chat | Challenge a recommendation with a conflicting record. Verify the calculation and who can resolve it. |
| [Foundry](https://palantir.com/docs/foundry/ontology/core-concepts/) | Trace a record through the business objects behind a report. | dashboard-records, first-day | Correct a conflicting relationship and check all dependent figures. |
| [Concat](https://github.com/jub0t/Concat) | Reorder a clip by editing the transcript. | content-word-cut, content-caption-editor | Verify captions and audio after several overlapping revisions. |
| [Video editing example](https://x.com/rileybrown/status/2130868898950263194) | Preview gaps between captions and remove only the selected gaps. | content-pause-cut | Check the original audio before cutting. Missing captions can cover speech. |
| [Video comparisons](https://x.com/rileybrown/status/2124581053314850904) | Compare a proposed edit with its exported result. | content-compare, content-campaign-review | Reopen a saved version and verify its exported timing and dimensions. |
| [Higgsfield](https://docs.higgsfield.ai) | Check a single approved order, original footage, exports and the eventual cost. | content-provider-options, content-spend, content-sourced-campaign, chat-paid-media | Verify actual delivery, price and charge with the live provider. |
| [Monid](https://monid.ai) | Find a tool and select the account that will use it. | market-app-guide, mcp-accounts | Verify the live service separately. Discovery does not confirm account access. |
| [Exa](https://exa.ai) | Review the address and requested access for a search tool. | plugin-folder, plugin-sign-in | Confirm the selected account can perform the intended search before promising results. |
| [Parallel](https://mcp.parallel.ai/mcp) | Review a remote tool before using it from a chat. | market-app-guide, plugin-sign-in | Check expiry, reauthorization and the scope of a real research result. |

## Agent harness reading list

These ten resources come from the Jeff Yu post above. The checks exercise Chausar with fictional data on the desktop. They do not run the example projects or establish a benchmark score.

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [Amp agent tutorial](https://ampcode.com/notes/how-to-build-an-agent) | Let the agent use a selected tool, then see its answer in the right conversation. | tool-selection, chat-reply-protocol | Remove permission between selection and invocation and confirm the answer explains the refusal. |
| [Minimal AI agent tutorial](https://minimal-agent.com/) | Recover a workflow after an unusable reply or missing tool without repeating a completed step. | workflow-preflight, workflow-generation | Return malformed output on a later turn and verify that an invalid request never reaches a tool. |
| [mini-swe-agent](https://github.com/SWE-agent/mini-swe-agent) | Trace a task from its first request through a failed step to the final result. | chat-jobs, workflow-history, run-record | Compare two overlapping assignments that finish in the opposite order. |
| [Learn Claude Code](https://github.com/shareAI-lab/learn-claude-code) | Keep parallel assignments separate when a person corrects one agent and another keeps working. | chat-queue-steer, chat-team-recovery | Withdraw a shared tool while a delegated task is waiting, then resume it. |
| [Learn Harness Engineering](https://github.com/walkinglabs/learn-harness-engineering) | Resume after a restart from saved progress and compare the delivered file with the reviewed revision. | chat-team-recovery, agent-finish | Change the source file during independent review and require another check. |
| [Building a Coding Agent From Scratch](https://building-a-coding-agent-from-scratch-course.decodingai.com/) | Check permissions on the working folder and recover an interrupted action from its saved receipt. | agent-files, chat-lost-action | Prove that an isolated worker cannot inherit another worker’s file grant on reconnect. |
| [Vercel Academy agent harness](https://vercel.com/academy/build-ai-agent-harness) | Inspect context use and keep completed branches intact when a workflow resumes. | chat-usage, workflow-generation | Force a context limit during a waiting branch and compare the tool requests before and after recovery. |
| [Tejas Kumar on agent harnesses](https://tej.as/blog/how-to-build-a-coding-agent-harness) | Give a task just the tools selected for it and keep follow-up work in its original conversation. | tool-selection, side-chat | Verify that one task cannot recover a deselected tool through a saved session. |
| [Notes by Lex on agent harnesses](https://notesbylex.com/building-an-agent-harness-from-scratch) | Inspect context use and choose when older details can be shortened. | chat-usage, scheduled-research | Return a very large tool result and verify that the shortened history preserves the latest correction and cited file revision. |
| [Pi design notes](https://mariozechner.at/posts/2025-11-30-pi-coding-agent/) | Verify which provider answers after a rate limit and whether work can continue from a saved reference. | chat-model-side, scheduled-research, chat-quota-recovery | Drop the connection before the first provider confirms an action. Require a status check before any retry. |
