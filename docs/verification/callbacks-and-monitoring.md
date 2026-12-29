# Task callbacks and audit forwarding

## Task callbacks (RZ-185)

The [HTTP tests](../../crates/engine/tests/openai_compat/http_tasks.rs) check that the owner and the client must both opt in. A sibling key, a different path and a loopback receiver are refused before the agent starts. A task without a callback can still finish.

The [retry test](../../crates/engine/tests/openai_compat/callback_retry.rs) starts with the request marker normally supplied by the transport. It removes the destination from the disposable vault before creating the run, so the worker records a definite failure before DNS. A scripted provider completes the task. The owner reduces the member's access to view only and the engine reopens at the retry deadline. The job finishes with one failed attempt and only the delivery ID in the receipt request.

The [delivery tests](../../crates/server/src/mcp_client/tasks/callback/delivery/tests.rs) exercise signing, payload limits, delivery IDs and receipt replay separately. A successful callback requires a public HTTPS receiver on port 443. These offline checks cannot verify DNS, TLS, receipt of the signed POST or acceptance by a third party.

## Audit forwarding (RZ-187)

The [server tests](../../crates/server/src/audit_forwarding/tests.rs) use an HTTP receiver bound to an ephemeral port on 127.0.0.1. The registered worker waits for committed events to age. The receiver refuses the first request with a redirect. The workspace goes on hold before the next attempt. After restart the worker skips the held event, delivers the following device event and clears the retry status. Each request contains one JSON line with the delivery ID, action and timestamp. The receiver checks the idempotency header and rejects private fixture text. Public HTTPS and ingestion by a monitoring service remain unverified.

## Reproduce offline

Use a local Rust toolchain with the dependencies already cached. From the repository root, run these checks in a disposable shell.

```sh
scratch=$(mktemp -d)
export CHAUSAR_HOME="$scratch/home" CODEX_HOME="$scratch/codex" TMPDIR="$scratch/tmp"
mkdir -p "$CHAUSAR_HOME" "$CODEX_HOME" "$TMPDIR"
unset CHAUSAR_LIVE_CODEX_HOME
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
cargo test --locked --offline -p chausar-engine --test openai_compat task_callback -- --test-threads=1
cargo test --locked --offline -p chausar-server --lib -- audit_forwarding::tests mcp_client::tasks::callback:: --test-threads=1
```
