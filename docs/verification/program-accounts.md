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

The [program roster](../../crates/providers/src/manage/roster.rs) has one built-in Codex slot per engine. The scripted account changes from Asha to Meera in that slot while the old refresh reply is held. The narrow Hindi view keeps Meera's reading after release. There is one initial connection test and no extra model turn. Separate UI tests cover two saved rows with identical names and a login replacement with an unchanged label. They do not establish support for two simultaneous native Codex slots.

The local ACP program changes sign-in while keeping the same deadline. The old review closes, the old notice cannot open the new account, and only one claim succeeds for the current notice. English and Hindi checks use a scripted desktop notification bridge. No live accounts, native notification delivery, purchases or real sign-in commands are involved.
