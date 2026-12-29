# Program limits and sign-in warnings

The [desktop comparison](../../ledger/status/desktop-comparison.json) pins Rakazo at `a5cee543e76b173e84361d05d2f375f5ed712b5d`. RZ-174 covers refreshing subscription allowances and reset times (`apps/web/src/pages/settings/UsageSettingsPanel.tsx`, `docs/models.md`). RZ-175 covers warning active users before a model sign-in expires (`packages/adapters/src/models/model-sign-in-expiry-notice.ts`). These are the recorded scope and paths. The upstream checkout was unavailable for a fresh offline comparison.

For sign-ins, shared work and billing, see [Choose an AI account for your business](../guides/ai-accounts.md).

## What the installed adapters can read

- [Codex](../../crates/providers/src/codex/health.rs) checks the Chausar login with `account/read`. For a ChatGPT login it requests `account/rateLimits/read`. Real refreshes can contact OpenAI. An empty result leaves usage unknown. Only an explicit account credit flag on a full, current window supports a credit warning.
- [Claude Code](../../crates/providers/src/claude/health.rs) checks version, local authentication and models. Its subscription label gives no remaining percentage or reset time. [ACP](../../crates/providers/src/acp/health.rs) has no quota reader here either. A context window, token count, usage error or API backup allowance cannot establish a program's subscription balance. No other local program adapter in this checkout supplies a supported read-only plan refresh.
- The [sign-in contract](../contracts.md) accepts an authenticated ACP program's explicit subscription sign-in and expiry timestamps. It does not infer them from usage resets or token lifetimes. A scheduled agent routine using that program qualifies for an owner notice in the final seven days. The settings row can show a current deadline without a routine. The test program supplies this metadata. Support in a released Hermes build and live renewal remain unverified.

## Reproduce locally

In `ui`, use a disposable home, a built local UI in `CHAUSAR_UI` and a local engine in `CHAUSAR_BIN`. Run the installed test tools.

```sh
node_modules/.bin/playwright test codex-limits-refresh.spec.ts ai-programs.spec.ts -g 'refreshes plan limits|desktop sign-in warning' --workers=2 --trace off
node_modules/.bin/vitest run tests/unit/{opencode-setup,chat-provider-recovery,plan-credits,sidebar-limits}.test.tsx tests/unit/notice-destination.test.ts tests/unit/words.test.ts
```

The [program roster](../../crates/providers/src/manage/roster.rs) has one built-in Codex slot per engine. The scripted account changes from Asha to Meera in that slot while the old refresh reply is held. The narrow Hindi view keeps Meera's reading after release. There is one initial connection test and no extra model turn. Separate UI tests cover two saved rows with identical names and a login replacement with an unchanged label. This particular test exercises replacement in the built-in slot.

The owner can also [add a named Codex account](../../crates/providers/src/manage/own.rs). Each named connection has its own sign-in and business grants. The [account checks](../../crates/agents/tests/codex_recovery/accounts.rs) exercise separate grants, a changed login during a request and pool selection while keeping a pinned account fixed. The [recovery checks](../../crates/agents/tests/codex_recovery.rs) use scripted accounts. Recovery requires a matching local receipt.

The local ACP program changes sign-in while keeping the same deadline. The old review closes, the old notice cannot open the new account, and only one claim succeeds for the current notice. English and Hindi checks use a scripted desktop notification bridge. No live accounts, native notification delivery, purchases or real sign-in commands are involved.

## First desktop connection and agent permissions

Run [personal-program.spec.ts](../../ui/tests/e2e/personal-program.spec.ts) from `ui` with the same local paths as above. The tests use the built desktop interface in Chromium, a loopback engine, disposable homes and a synthetic Hermes executable. No external account or native app is involved.

```sh
node_modules/.bin/playwright test tests/e2e/personal-program.spec.ts --workers=1 --trace off
```

- **OB-onboarding-004.** At 390 × 780 in Hindi, the owner can inspect the full-access explanation and cancel. Discovery and a submission missing the sign-in disclosure start no process. Agreement permits the account check and empty session. Selecting and testing a model sends one test prompt. Two businesses have work waiting. Only Meera’s request runs after a separate grant. A review for Meera cannot grant access to Asha. Disconnect, restart and reconnect require new consent and leave both businesses without access.
- **Login change.** The program reports a new sign-in time with the same expiry and no account label. The open review closes. The separate test “a changed Hermes sign-in rejects an in-flight business grant” submits the old review after the check, then expects only a fresh review to work. The engine binds the review to the reported sign-in. Repeating a check for the same login keeps the review valid. Timestamps alone do not identify who signed in.
- **OB-agents-009.** With an English chat open, a second desktop window raises Ira’s autonomy after confirmation. The existing program request stays pending. Lowering autonomy withdraws it, removes the approval button and marks the run uncertain. The fixture receives no permission to execute and never runs the command.

Chausar asks per program and business. First launch grants no universal access. Chausar has four autonomy settings and leaves pending decisions to the owner on increases. These checks do not establish the comparison product’s three sandbox modes across providers, automatic approval of pending work, or enforcement inside a real personal program.

## Interrupted Codex chats on restart

For OB-providers-025, run `cargo test --offline -p chausar-agents --test codex_recovery` in a disposable home. The [grouped recovery tests](../../crates/agents/tests/codex_recovery/grouped.rs) record helper process IDs and thread IDs in separate fictional account folders. Each [helper](../../crates/agents/tests/codex_recovery/program.rs) holds a file lock until exit, so the tests can verify shutdown. They interrupt six interleaved chats across two accounts. Each account reads its own threads in sequence through one helper. A paused read leaves the other account free to finish. A second restart reads no additional history and leaves each reply in its original chat exactly once.

The [reader](../../crates/providers/src/codex/recovery.rs) checks the personal login before each history request. It can read an unloaded thread (`notLoaded`) when the local program supports exact thread, turn and item reads. It never resumes the thread or starts a model turn. Each chat gets 15 seconds after reaching the front of its account queue and at most 32 pages of 100 items. The group holds a weak reference to the account. The ordinary Codex process can exit after ten minutes idle or at engine shutdown.

A stale turn, refused read, helper exit or timeout leaves the next chat eligible for its own check. After a timeout the engine stops the helper only if no other work or sign-in is using it. [Publication](../../crates/agents/src/run/codex.rs) requires the same authorized request and compatible local transcript. An ambiguous or detached history entry cannot supply a missing receipt. Failed verification removes the active binding and keeps the index for explicit erasure. No live subscriptions or installed Codex versions were tested.
