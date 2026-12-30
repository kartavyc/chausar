# Choosing an account for a new chat

Automatic choice starts off. On the host, open the agent’s details and find
**First account for new chats**. Choose **Review accounts**, check the usual
account and at least one other account, then choose **Use selected accounts**.
Each approved account can receive the opening message and the agent’s permitted
work context. Its normal charges and the agent’s budget apply. The setting is
local to this workspace and agent. **Turn off for new chats** leaves existing
chat choices in place.

This applies to the first owner message in a new, direct, single-agent chat.
The agent must use the usual AI and allow switching. An explicit choice, a
required AI, pending switches and existing sessions keep their normal routing.
Pausing work stays effective. Group, channel, task, routine and delegated work
do not participate. Enabling the setting never changes an already admitted run.

## How the first account is chosen

- The usual account establishes the service, model and thinking level. Personal
  Codex logins compete only with personal Codex logins. Official OpenAI and
  Anthropic API accounts compete only within their own service. Each login must
  have worked, still have workspace permission and offer that exact model.
- Chausar compares the percentage left in the tightest known limit window.
  A reading expires at the first reset or after one minute, whichever comes
  first. Missing, future, expired and exhausted readings cannot win. Ties go
  to the usual account first, then the other accounts in the displayed order
  (stable account IDs). Adding an account never approves it.
- The review and selection use existing readings without spending a request.
  API readings come from the latest eligible response on the same client,
  workspace and model. After a restart these readings are empty. A manual
  request may incur a charge. Codex uses recent checked plan limits and
  verifies the personal login again before opening or resuming a thread.
- If no approved account qualifies, the first request stops. Check limits in
  AI settings and start a new chat, or choose an AI explicitly in this chat.
  Recheck the list after changing the usual AI, replacing a login or restoring
  its permissions. A changed login cannot inherit an earlier approval.

## Continuity and limitations

The selected login, model and thinking level become the chat choice. The
workspace default stays unchanged. Usage and message attribution follow the
actual provider and model. A missing price stays unknown. Allowance estimates
cannot guarantee a request will fit or predict its price.

The chat keeps the selection across restarts and later allowance changes.
Automatic backups and separate pre-turn compaction are disabled for these
chats. Long chats may reach context limits sooner. If access changes, check
the account or explicitly choose an AI. Automatic selection never migrates
history or resumes another login’s session. Changing the AI manually follows
the existing chat switch rules.

After a detected backup restore, review the accounts again. A restored list cannot prove that the owner still allows each account to receive new chats. Opening requests waiting on that approval stop when the approval is missing.
