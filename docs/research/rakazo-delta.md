# Rakazo desktop comparison update

The [comparison ledger](../../ledger/status/desktop-comparison.json) now contains 202 Rakazo checks. RZ-045 through RZ-202 add 158 checks to the original 44. Of the additions, 118 are partial, 38 are missing and 2 are unverified. The nine existing tested rows retain their earlier assessments. These counts describe selected tasks. They cannot establish the share of Rakazo that Chausar can replace.

## Sources and method

- The ledger stays pinned to [Rakazo a5cee54](https://github.com/elie222/rakazo/tree/a5cee543e76b173e84361d05d2f375f5ed712b5d). The newer comparison uses [Rakazo e15b826](https://github.com/elie222/rakazo/tree/e15b826175fff4ea7e8c34241916678dbdb392a4), the supplied checkout’s HEAD and the revision in the [desktop review](desktop-comparison.md). Both were read from local Git objects. A later upstream tip could differ.
- Local evidence comes from Chausar’s public source at `e10b2a1214e9a651ae1b3b115046c841257dcf43`. The review followed entry points in Rakazo’s `apps/desktop/src/main`, `apps/chrome`, `apps/web/src` and `apps/api/src` into `packages/adapters/src`, `packages/core/src` and `packages/db/src`. It used product docs and test cases to locate expected outcomes, then compared the closest public implementation or fixture. Each row names a task, local evidence, its limit and upstream paths.
- Run [the checker](../../scripts/desktop-comparison.py) with `python3 scripts/desktop-comparison.py` to validate identifiers, status and local references. A separate `git ls-tree -r` comparison found all 129 distinct local evidence files at the public base and all 257 distinct upstream paths in the additions at both Rakazo revisions. Of those upstream files, 41 changed contents, affecting the references of 48 rows. The examples below describe selected changes. A changed file alone says little about the outcome of a task.
- This was a source review. No product code or tests ran. The review used no accounts, physical devices or live services. A partial finding identifies related local behavior with a specific limit. Missing means the named workflow was not found in the public paths reviewed. The two unverified additions concern MCP output schema validation (RZ-082) and image handling in large results (RZ-083). Reading the client wrapper could not settle either.

## What the additions cover

| IDs | User or operator task | Partial | Missing | Unverified |
| --- | --- | ---: | ---: | ---: |
| RZ-045–066 | Start, recover and update the desktop, route notifications, select screen context and pair a computer | 19 | 3 | 0 |
| RZ-067–093 | Connect accounts, control MCP tools, install plugins and expose bot tasks to clients | 16 | 9 | 2 |
| RZ-094–117 | Configure routines, follow missed work, review actions and limit spending | 19 | 5 | 0 |
| RZ-118–122 | Separate private memory, set retention and manage external recall | 4 | 1 | 0 |
| RZ-123–137 | Install or revoke page apps, use live data, collaborate and publish | 11 | 4 | 0 |
| RZ-138–154 | Manage bots and templates, quote messages and find prior work | 15 | 2 | 0 |
| RZ-155–171 | Link messaging, handle calls and recordings, and recover remote computers | 10 | 7 | 0 |
| RZ-172–176 | Choose model fallbacks, inspect limits and review provider consent | 4 | 1 | 0 |
| RZ-177–193 | Administer accounts, public APIs, audit, pause, transfer and recovery | 12 | 5 | 0 |
| RZ-194–202 | Navigate and personalize the desktop, inspect tool results and check a provider | 8 | 1 | 0 |

## Where the newer source changes the question

The table gives paths in the newer Rakazo tree unless it names the pin. IDs locate the related comparison at the pin. Later features do not count as evidence for an earlier revision.

| Related checks | Newer Rakazo behavior and source | What Chausar’s evidence establishes |
| --- | --- | --- |
| RZ-028–030, 052 | `apps/desktop/src/main/mac-apps/mac-app-consent.ts` scopes native approval by server origin and Mac app. Revocation invalidates a late Allow. `apps/desktop/src/main/windows/app-menu.ts` adds the revoke action. | The [Mac helper fixture](../../ui/tests/e2e/mac-desk.spec.ts) checks discovery without reading private data. A grant shared accidentally between two servers would need a separate check. |
| RZ-044 | `apps/api/src/threads/dashboard.ts` and `apps/web/src/pages/space/Dashboard.tsx` bring questions, connection requests and MCP decisions into a dashboard with viewer checks. | [Dashboard decisions](../../ui/tests/e2e/dashboard-decisions.spec.ts) cover owner review and exclusion from shared outputs. [Home questions](../../ui/tests/e2e/home-questions.spec.ts) cover a separate workflow. Check each request type and viewer independently. |
| RZ-068, 184–185 | `apps/api/src/integrations/connection-follow-up.ts` queues a run with the prompt. `packages/adapters/src/tasks/public-task.ts` and `packages/adapters/src/tasks/task-callbacks.ts` now follow a run by task ID. | [Handoff tests](../../crates/agents/tests/task_handoff.rs) address authorship and reviewed excerpts. An external client still needs a stable task identity across reconnects, new attempts and callback retries. |
| RZ-085–086 | `packages/adapters/src/integrations/mcp-outgoing-draft.ts` recognizes Cc and Bcc and distinguishes a single recipient from a list. | [MCP email review](../../crates/connect/src/mcp/email.rs) recognizes a specific Gmail action. The [Gmail fixture](../../ui/tests/e2e/chat-gmail.spec.ts) covers recipient changes. Other schemas and nested batches need their own review checks. |
| RZ-109–110 | `packages/adapters/src/routines/strategic-initiative.ts` adds private primary-bot check-ins. Failed and silent runs also use the allowance. | [Home initiative](../../crates/business/src/initiative.rs) counts suggestions shown per workspace day. Compare the number of background attempts separately from the number displayed. |
| RZ-111–115 | `packages/db/src/bots/approval-settings.ts` and `docs/approvals.md` describe an equal or stricter mode for unattended work. At the pin, `packages/core/src/runs/action-approval.ts` already distinguishes unanswered requests in watched chats from unattended requests with a 30-minute default. | [Local approvals](../../crates/kernel/src/approval.rs) schedule a seven-day deadline for new requests. Test what happens when a reviewer returns after expiry or changes a rule while a job waits. |
| RZ-133–135 | `apps/api/src/content/page-collaboration.ts` checks that the page owner remains active and omits pages whose owner left the space. | [Paired viewer access](../../ui/tests/e2e/dashboard-live.spec.ts) covers loss of access by the viewer. Check loss of access by the owner separately, including previously opened links. |
| RZ-155 | `docs/messaging-apps.md` adds a second confirmation by reply after the linking code identifies an account. | [Inbox routing](../../ui/tests/e2e/inbox-routing.spec.ts) covers internal assignment. External sender confirmation and relinking remain separate questions. |

## Highest-impact next checks

1. **Account isolation and tool review (RZ-072–086, 092).** Use two fictional accounts and simultaneous runs against a local MCP fixture. Revoke one account mid-call, try a stale decision and inspect which account receives progress and results. Return a mismatched schema and an oversized image to settle RZ-082 and RZ-083. Check external task access separately from the [toolbox for one agent turn](../../crates/agents/src/mcp.rs).
2. **Unattended work and operator recovery (RZ-105–115, 188).** Interrupt a scheduled run while it awaits review. Advance the clock, change the rule, restart and deliver the same tick twice. Check for one outcome, no unapproved effect and an explanation of skipped work. The [workspace hold](../../crates/kernel/src/hold.rs) keeps events until the workspace wakes. Rakazo’s `apps/api/src/cli/admin/space-pause.ts` describes dropping inbound work. Make the chosen behavior clear before an operator pauses.
3. **Page access and actions (RZ-123–136).** With two viewers, compare a [published snapshot](../../ui/src/features/dashboards/share-dialog.tsx) with a live page after an edit. Revoke access while the page is open, then retry a list change and a routine launch. Inspect which identity supplies the data and whether a repeated click repeats the action.
4. **Desktop recovery and consent (RZ-045–066).** Open two server windows, interrupt one connection and follow a notification or deep link. Verify focus, retained drafts and the account that receives the request. Revoke a pending native grant and confirm a late response cannot restore it.

## What remains unreviewed

The original 44 findings were left in place. This pass did not inventory every tool, provider, transport, keyboard shortcut or newer commit. Native installers, signing and updates on each OS, physical capture and audio devices, mobile clients, enterprise identity deployments, hosted metering and real backup restores still need direct evidence. The [inventory instructions](desktop-comparison.md#reading-the-inventory) describe when a finding can be upgraded to tested.

One documentation lead remains outside the counts. At the pin, `docs/routines.md` describes 30 days of reported and skipped item history. `packages/db/prisma/migrations/20270316000000_drop_routine_items/migration.sql` retires the table and setting, and the reviewed `apps/web/src/pages/routines/routine-editor/model-settings.tsx` does not establish that control. Trace any replacement storage and editor path before counting it as a separate capability.
