# What the references mean for Chausar

Start with the task a person should be able to finish. Each check below names one or more local tests in [the desktop checklist](outcomes.md). The last column sets a higher bar or identifies an edge case worth testing. A passing local example only proves the behaviour it exercises. Use the [desktop comparison](desktop-comparison.md) for individual OpenBot and Rakazo findings.

Run `node scripts/check-outcomes.mjs --references --files` from the repository root to get the test selection. Use the same `--references` flag before the report and output paths when checking that selection. The regular check includes every workflow. Both commands reject a source whose local check is missing. A reference can inspire several features, and the named check is a starting point.

## Product links

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [OpenBot original repository](https://github.com/nightly-labs/openbot) | Bring an agent into a group, select who answers first and continue the conversation. | chat-team, chat-queue-steer, sidebar-agents | Check role changes while an answer is in progress. |
| [OpenBot templates](https://open.bot/templates) | Inspect an agent’s work and tools before installing it. | market-discovery, market-app-guide | Complete a first task after setup with only the selected tools. |
| [OpenBot interactive replies](https://x.com/0penBot/status/2127741915059589159) | Explore a chart or form and send a considered reply from chat. | generated-replies, chat-generated-ui | Check that a real provider can create the requested fields and revise them after a reply. |
| [Running agents in production](https://x.com/mardehaym/status/2130913771908694346) | Apply a limited grant once and enforce its scope across concurrent work. | approval-window | Reconcile cost, retries and outcomes across isolated workers. |
| [LangChain persistent agents](https://x.com/LangChain/status/2130360468778999901) | Return to a background task, see why it stopped and follow its result. | chat-jobs | Recover after a worker restart without repeating external work. |
| [Muse tools and skills](https://x.com/HYhongyu8/status/2131232002020102507) | Select and review a combination of research, editing or design skills. | market-sets | Run each installed tool against its promised output. A listed tool may still need setup. |
| [Hermes Marketplace](https://hermesagent.com/marketplace) | Give an agent a specific set of skills for its next task. | market-set-draft | Confirm each tool works after a dependency changes. |
| [Rerun](https://rerun.build) | Catch up with a team from the first unread item. | chat-catch-up | Review the right task across several busy teams and devices. |
| [Ether](https://www.ether.dev/intro/) | Turn work into a reusable configuration and share a reviewed version. | market-sharing, playbook | Check private data and access when moving across organisations. |
| [NVIDIA auto-ontology](https://github.com/NVIDIA/auto-ontology) | Trace a dashboard number to changes in its business records. | dashboard-records | Explain conflicting links and let the owner correct them. |
| [Customer relationships](https://x.com/anandv2409/status/2122374256952741988) | Find a customer immediately after adding them and follow their history. | first-day | Prepare a call brief from dated evidence and flag a stale follow-up. |
| [Firecrawl job tools](https://alexandria.firecrawl.dev/go/jobtools) | Match a candidate to a role and record the decision. | careers | Trace a new vacancy to its source, deduplicate it and honour a change of mind. |
| [Atria](https://tryatria.com) | Review creative inputs, cost and missing setup before ordering. | content-provider-options | Verify the specific provider can deliver a usable asset and reconcile its actual charge. |
| [Benson](https://www.usebenson.com) | Interrupt a spoken answer without losing the intended recipient. | voice-live, voice-turns | Check speech on a real device and across agent changes. |
| [NVIDIA NOCA](https://docs.nvidia.com/noca/docs/overview) | Select the target computer explicitly for a task. | agent-computers | Ensure a host can see, decline and stop a remote session. |
| [Hafez desktop tasks](https://x.com/a_hafez12/status/2136872987408183405) | Start a computer task without losing the conversation or changing permissions. | computer-home | Check takeover on another machine with a separate identity. |
| [Riley Brown](https://x.com/rileybrown/status/2137069986057175453) | Pick the right model and keep a record of which one answered. | chat-model, content-pause-cut | Distinguish account entitlements from the separate [video editing example](https://x.com/rileybrown/status/2130868898950263194). |
| [Yahia’s browser example](https://x.com/mynameisyahia/status/2136600493916889221) | Read page text and return to the interactive tab. | browser-reader | Check that navigation invalidates an old selection and that forms remain private. |
| [Omar’s workflow example](https://x.com/omarships/status/2136969224690217046) | See completed work, who handled it and the evidence behind it. | work-overview | Distinguish a finished task from independently reviewed work. |
| [Codez on verification](https://x.com/0xcodez/status/2136936459206623630) | Inspect a claim before accepting a result. | agent-finish, chat-deliverable | Change the inputs, cancel or interrupt the task, then repeat the check. |
| [Ryan Darani on search](https://x.com/searchforryan/status/2136773531077599253) | Choose a destination and review suggested internal links. | content-links | Inspect relevance and placement before applying edits. |
| [OpenAEO](https://x.com/spreadjam/status/2127504549909078019) | Explain which customer questions need better evidence. | content-visibility | Check a second collection period against the same questions and distinguish sampling changes from real differences. |
| [OpenRustBot](https://github.com/esmworks/openrustbot) | Review opportunities by urgency and income, then inspect their source. | home-work-review | Verify each proposed action resolves a real finding without duplicating work. |

## Additional links from the build directive

| Reference | Task in Chausar | Local check | What to check next |
| --- | --- | --- | --- |
| [OpenBot source](https://github.com/openbot-hub/openbot) | View a browser tab and hand it back after taking over. | chat-browser | Reconcile the implementation with the latest upstream navigation and controls. |
| [OpenBot product](https://open.bot) | Preview the first request before starting work. | first-choice, first-start | Check time to first useful result for a new user. |
| [Hermes Agent](https://github.com/NousResearch/hermes-agent) | Schedule work and identify which run produced a result. | workflow-history | Distinguish a manual retry from a scheduled or missed run. |
| [Codex](https://github.com/openai/codex) | Steer the current turn without releasing other queued work. | chat-queue-steer | Recover the same task after provider interruption. |
| [T3 Code](https://github.com/pingdotgg/t3code) | Recover drafts and attachments after switching conversations. | chat-drafts | Recheck competing windows, uploads and account boundaries. |
| [n8n](https://github.com/n8n-io/n8n) | Insert a workflow step and undo it safely. | workflow-insertion, workflow-preflight | Inspect inputs and recover one failed branch without replaying its siblings. |

## Related examples and named products

- [Rakazo](https://github.com/elie222/rakazo) informs the distinction between reviewing meeting notes and joining a call, between in-app voice and telephony, and between a linked server and a private computer. Check each of those separately.
- [Benson source](https://github.com/kenveroworks/benson), [Blood Browser](https://github.com/context-dot-dev/blood-browser) and [Hafez’s examples](https://x.com/a_hafez12/status/2137017775830839491) guide tab context, voice and control handoff.
- [OpenFactory](https://github.com/AgentlyLabs/openfactory), [independent verification](https://github.com/poteto/verification-skill-example) and [OpenRustBot’s work finder](https://github.com/esmworks/openrustbot/blob/c1247a9ff1e20a1a06c36666dc3fc4316578aa3b/crates/server/src/work_finder.rs) guide the journey from a finding through assignment to proof.
- Use Wonderful OS, [DecisionX](https://www.decisionx.ai/) and [Foundry](https://palantir.com/docs/foundry/ontology/core-concepts/) to question what a dashboard figure means, who can act and how to resolve a disagreement.
- [Concat](https://github.com/jub0t/Concat), [video comparisons](https://x.com/rileybrown/status/2124581053314850904) and [Higgsfield](https://docs.higgsfield.ai) inform the editing and export checks. Verify the resulting file, timing, captions and charges.
- Use [Monid](https://monid.ai), [Exa](https://exa.ai) and [Parallel](https://mcp.parallel.ai/mcp) as connection examples. Distinguish discovering a tool, signing in to it and successfully using it on the intended account.
