# Checking a local support report

Run `chausar diagnostics --out support.tar.gz` on the affected computer. Use the same
`--home` as the engine. Choose a fresh output path. The command also works when
the engine cannot start. It creates a local archive and sends nothing.

Review the five JSON entries before sharing. On a Mac, `tar -xOzf support.tar.gz runtime.json`
prints one entry without unpacking the archive. Use the same command with the other entry names.

- `about.json` gives the collecting program's build, platform and collection time.
- `status.json` gives the engine lock state. A busy lock alone cannot prove the
  service is responding. The reported engine build and start time come from local
  launch metadata while the lock is busy. Missing information or an unrecognized
  build label can give `null`. Check the recorded damage time against collection
  time. A damage marker can outlive the problem.
- `doctor.json` distinguishes a missing database from one that diagnostics could
  not read safely. A busy database or incomplete SQLite sidecars can prevent a
  safe read. Leave those files in place.
- `runtime.json` counts failed runs and jobs in the previous 24 hours, queue
  states, saved MCP states, outgoing workspace moves and current holds. Numeric
  timestamps are Unix milliseconds. MCP update time describes a saved record.
  No services are probed.
- `logs/summary.json` counts severity levels in complete records from the last
  64 KiB of each of up to six local logs. The latest sampled error time is UTC.
  Check the number of sampled and truncated files before interpreting zero errors.

An unavailable section has no count. A partial section can omit rows. Each table
is limited to the 50,000 highest row IDs. Error categories cover at most the
5,000 latest failures within that sample. Unknown, malformed and oversized
errors count as `unclassified`. The report excludes raw logs, credentials, home
paths, service addresses, user filenames, workspace names, IDs and message text.

## Interrupted workspace move

Collect a separate report in each home. A saved `checked` stage records a verified
import. After interruption, both copies can be held. On restart the original can
become active again while the destination remains held as `arrived`. An outdated
wake review can then leave `checked` with an error and no `leaving` hold. Review
what would start again before retrying. On success, expect `archived` and a
`left` hold at the source, and the arrival hold lifted at the destination.

Counts cover the whole installation. They cannot identify a particular workspace
or prove which copy is active. Confirm the workspace and file on the destination.
An arrival hold can also come from a file import.

## Reproduce locally

Run the two focused suites in a checkout with the Rust dependencies already cached.

```sh
cargo test --offline --locked -j 1 -p chausar-cli --bin chausar admin::diagnostics -- --test-threads=1
cargo test --offline --locked -j 1 -p chausar-cli --test diagnostics -- --test-threads=1
```

The second suite uses disposable homes and loopback ports. One test deliberately
stops a child engine after the import check. It verifies recovery, rejection of a
stale review, matching row and byte counts, and the destination file's contents.
It does not exercise remote hosting, enrolled devices, member account continuity
or live provider sign-ins.
