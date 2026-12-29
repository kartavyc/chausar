# Preparing a long chat on this computer

This covers the engine part of OB-messaging-020 and the default timing in OB-settings-015. The tests use synthetic accounts, temporary workspaces and a manual clock. They inspect what the model receives. They do not establish how a live model will answer.

## When a saved session is nearly full

After a completed single-turn owner reply reaches the measured threshold, the engine can schedule `agents.prepare_replay` for one minute later. This job reads local history and stores positions and validation data alongside the session reading. It makes no model request, runs no program, changes no files or provider sessions and leaves the visible transcript and summary intact. The existing opt-in and reserved cost limit still apply to background model summaries for stateless providers.

The local job needs an idle direct chat with one active agent and the original verified account. The replay may include owner text and file references and plain replies by that agent with matching provenance. It skips edited or incomplete history, tool exchanges, unverified managed sessions, unfinished work and explicit shortening requests. It examines at most 400 messages, 1,200 parts and 2 MB of part data since the previous summary.

Only an older, unpinned agent reply above 1,024 estimated tokens can be shortened. The plan keeps roughly 768 UTF-8 bytes at each end and marks the missing middle. The original remains searchable. The plan must save at least 1,024 estimated tokens and fit both half the reported window and the history threshold. It never cuts an owner message or the latest exchange. Important details in the middle of an older reply may require a transcript search.

When a fresh owner request arrives, the engine checks the binding, permission history, timing, current work and new input again. An eligible replay starts a fresh session on the same account in the ordinary reply. It uses the normal file revision checks. The earlier provider copy remains tracked for privacy cleanup. The ordinary reply can use credits. With no usable plan the normal foreground compaction rules still apply.

## Corrections and decisions

When history is summarised or dropped, a direct chat can recover up to four recent complete owner messages from the shortened portion, newest first within a shared 2,000-token estimate, presented in chronological order. An oversized message stops recovery at that point. Only text parts enter the quotations. They are labelled as historical evidence and grant no permission. A successful native compaction also supplies this evidence in the first resumed input, because a program may ignore replay history. Normal approval and cancellation checks still decide whether any action may run.

## Adapter limits

| Adapter | What the engine can use |
| --- | --- |
| Claude Code | A saved session, usage and a positive main-model context window. Foreground native shortening needs a confirmed `/compact` on the same session. |
| Codex | A saved thread, measured context and `modelContextWindow`. Foreground native shortening uses `thread/compact/start` and waits for completion. No Codex cache control was added. |
| Pi via custom ACP | Requires advertised session load or resume and a positive `usage_update` size with usage. There is no Pi-specific native compact command here. |
| OpenCode via ACP | Same session and usage requirements. Foreground native shortening additionally needs an offered compact command, a remembered working directory and an eligible session. |
| Other ACP programs | Same local checks. A program that cannot resume or report pressure cannot use this preparation. |

No named CLI was launched. A runtime with no verifiable managed login cannot use this plan even if it advertises sessions. There is no guarantee about private runtime memory, a provider's own automatic shortening or retention of a prompt cache.

## Timing and verification

A host owner can call `conversations.context_policy` and `conversations.set_context_policy` with no workspace for the server default. The setter compares `previous` with the current timing. A workspace with a saved timing retains it. Other workspaces inherit the default, initially Standard. Earlier, Standard and Later use 65%, 80% and 90% respectively. The desktop selector remains workspace-scoped. No per-provider size or cache setting is added.

Run the focused tests with a temporary home and offline dependencies.

```sh
cargo test --offline -p chausar-agents --test session_preparation --test context_policy --test context_recovery --test compact_command --test server_experiments --test direct_context --test provider_handoff -- --test-threads=1
```

The session preparation tests cover restart before and after preparation, native capability on and off, a draft quote corrected from 20 to 15 dresses, an attached swatch file, a pending lining choice, a declined send, cancellation, account replacement, timing changes and pause. They also check a deliberately wrong summary that claims permission to send, a reply larger than the replay budget and a native resume that uses only the current input.
