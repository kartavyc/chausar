# Summary timing for one AI connection

This check covers the summary controls in OB-settings-015 and OB-providers-012. In Settings → AI, the local host owner can choose a timing for one connected account in the current workspace. **Workspace default** follows later changes to that workspace, including its inherited server default. Choosing the same timing by name pins it.

| Choice | Measured context | Estimated chat history without a saved session |
| --- | ---: | ---: |
| Earlier | 65% | Over 24,000 tokens |
| Standard | 80% | Over 36,000 tokens |
| Later | 90% | Over 39,000 tokens |

A fresh request can push the last measured reading across a threshold. The engine can also use the history estimate on a stateless connection. Saving a choice sends no prompt and leaves the transcript, pending approvals and explicit shortening requests in place. Automatic shortening still requires eligible work and enough older history or native support. Background model summaries still require consent and a spending limit.

## Local checks

- `crates/agents/tests/provider_summary.rs` exercises the real operations, restart, stale edits, workspace boundaries, member and remote access, disconnect, replacement, and two accounts sharing a model. It checks native compaction counts, the exact request following a stateless summary, and whether editing a different connection leaves queued work eligible.
- `crates/agents/tests/session_preparation.rs` checks a prepared replay with a corrected quantity and an outstanding choice. Restoring the default before the next request keeps the original session.
- `ui/tests/e2e/provider-cache.spec.ts` uses two synthetic accounts and two workspaces. It checks the English and Hindi selectors, engine restart, default changes, restoration and workspace access. The local OpenAI stand-in records any unexpected prompts. `ui/tests/unit/context-recovery.test.tsx` checks the displayed reading and warning against separate account and workspace thresholds.

The scoped read is `conversations.context_policy {provider_id}`. Return its `provider` object with `previous`, `expected_scope` and `timing` to `conversations.set_context_policy`. To restore, also send `inherit: true` and the reviewed `provider.workspace_timing` as `timing`. In `conversations.context`, each agent's optional `provider_policy` overrides the workspace `policy` for that row. Only the settings read includes the edit revision.

## Limits

These checks use scripted replies and local fixtures. They cannot establish live usage accuracy, what a model will remember or when an external program may shorten its own session. A provider that reports no window gets no invented percentage. The setting stays on this engine. Replacing a client, disconnecting or withdrawing access retires the old choice. Codex caching remains provider-managed. Changing cache requests cannot erase an existing cache.
