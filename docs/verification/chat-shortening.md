# Shortening a long chat

A shop owner asks for a quote for 20 dresses, says to keep it as a draft, then changes the quantity to 15 while the reply is in progress. Shortening the older history after that reply keeps both instructions together. The next reply can use the corrected quantity and still see the original restriction on sending. The transcript stays in place.

## What to check locally

- Open **Chat history and AI usage**. The desktop meter appears five percentage points before the chosen summary timing. With 61% reported, switching from Standard to Earlier shows a warning without calling the AI. An estimate without a measured percentage never triggers it.
- In a direct chat with an older exchange, choose **Shorten after this reply** during a reply. The separate request can use AI credits. Pending approvals and the current reply finish first. Stopping the reply cancels the request. A changed account or a revoked workspace grant invalidates the reviewed request. An empty result leaves the original history available.
- If a reply has exhausted a limit, open **Review limits** from the meter. Resume the work with the necessary permission before shortening. Reviewing a limit does not extend it. A resumed tool call keeps the existing journal.
- When a provider reports usage and a window but saves no session, a large follow-up can trigger automatic shortening before the next reply. Only messages beyond the recorded position add to the last reading. The estimate cannot guarantee that an oversized request fits. Automatic shortening still skips unfinished continuations and runs with time, cost, turn or token caps.

The engine returns `summary_paused` and an optional `idle_revision` from `conversations.context`. Send the revision with `conversations.compact_now` when `can_compact_now` is true. During a reply, a revision with `can_compact_now` false offers `conversations.compact` with `when_idle: true`. The revision checks the chosen connection again and grants no access by itself.

The Rust tests in `context_recovery`, `compact_command`, `context_policy`, `direct_context` and `server_experiments` use temporary homes and scripted providers. The UI tests in `context-recovery.test.tsx` and `chat-usage.test.tsx` cover the meter and recovery controls. The local browser scenario in `chat-usage.spec.ts` checks the timing switch with a saved reading.


## After a restart

The [session checks](../../crates/agents/tests/session_preparation.rs) use a scripted provider to check that Chausar can prepare the next request locally, use it once on the same account after restart and keep the owner's correction. A pending approval still needs an answer. Changing accounts or cancelling the work discards the prepared request. These checks do not establish how a live provider retains its own history.
