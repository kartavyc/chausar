# Remote computers for agents

The engine host can connect a remote computer provider. In **Settings → Computer control → Remote computers**, the workspace owner assigns each agent a private computer or the workspace's shared computer. The owner explicitly starts and stops compute. A start can incur provider charges.

Each private computer has one fixed workspace and agent. A shared computer belongs to one workspace. Its assigned agents each have their own folder and can opt into the shared folder for a file operation. Changing an assignment revokes access to the previous computer and keeps its files in place. Stop preserves the disk. Remote computers and assignments stay with the original engine and provider when a workspace moves.

## Engine configuration

| Environment entry | Value |
| --- | --- |
| `CHAUSAR_REMOTE_COMPUTER_DRIVER` | Absolute path to an executable that connects to the remote provider. |
| `CHAUSAR_REMOTE_COMPUTER_BACKEND` | Stable identifier for the provider installation, account, and disk namespace. Use a different value when any of those changes. |
| `CHAUSAR_REMOTE_COMPUTER_METERING` | `running` if compute is charged only while running, or `always` if the provider can bill after stopping. Omission means Chausar has no metering information. |

The executable runs with a cleared environment except for a system `PATH`. It can read operator-managed provider configuration and credentials from its own protected installation. Provisioning, authentication, and isolation on the remote host are the driver's responsibility. Only configure a driver you trust to enforce the protocol. Without one, the engine reports that the provider is unavailable.

## Driver protocol

Each process reads one UTF-8 JSON object from stdin and returns one JSON object on stdout. A successful response uses exit code zero. Input is in the form `{"version":1,"request":{...}}`. The engine bounds the runtime and output. The driver must finish or safely reconcile an operation even if the local caller disconnects.

Every request gives the driver a `target` with `id`, `workspace_id`, `scope` (`private` or `shared`), and `agent_id` (null for a shared computer). The expected durable disk ID is the target ID followed by `-disk`. The driver must bind this full identity to the provider's actual resource and confirm its attached disk. Account credentials, guest credentials, and console links stay at the provider boundary.

| Operation | Additional input | Response |
| --- | --- | --- |
| `inspect` | | `status` |
| `start` | `generation`, `require_existing_disk` | `status` |
| `stop` | `generation` | `status` |
| `ensure_layout` | `generation`, `agent_id` | `ready` |
| `list_files` | `generation`, `location` | `files` with `names`, or `not_found` |
| `read_file` | `generation`, `location` | `file` with `base64`, or `not_found` |
| `write_file` | `generation`, `location`, `base64`, `key` | `written`, or `not_found` when the folder does not exist |

Each response includes a `result` whose value appears in the table. The `status` response additionally contains a `status` object with `phase` (`running`, `stopped` or `missing`), the last applied lifecycle `generation`, `disk_id`, optional `disk_used_bytes` and `disk_free_bytes` together, and optional `active_work`. Report activity only when the provider can measure it. Report `missing` with a null disk ID only when authoritative. An unavailable lookup must fail the call.

Starts and stops for a target are ordered by generation. Repeat requests at the same generation are idempotent. A stop records its generation durably even if the compute and disk have never existed, fencing off a delayed start. Stop destroys or stops compute as appropriate while preserving any disk. With `require_existing_disk`, start must fail if the original disk cannot be attached. Lifecycle requests must never change resource ownership or substitute a different disk. File and layout requests must verify the running generation and mounted disk before touching it.

`ensure_layout` creates `files` for private computers or `agents/<agent_id>/files` and `shared` on shared computers. File requests provide `location.directory` under that disk and a relative `location.path` (empty only when listing the root of the given directory). The driver must enforce the exact workspace and directory boundaries during filesystem access, including refusing links and special files. A write replaces one regular file atomically and deduplicates by its key. Text files are limited to 128 KiB, and listings to 256 names. Drivers must not expose sibling agent folders, host paths, provider credentials, or guest configuration through the file API.

## Automatic stops

With `running` metering the worker checks the current generation every minute. Ten minutes after start or the last foreground file operation it requests a stop. The disk stays assigned. A confirmed running task (`active_work: true`) or an explicit timed hold (`awake_until` in Unix milliseconds) protects execution. Report `passive_view: true` while someone is watching and `background_work: true` for background activity. Passive viewing alone has a two-hour limit from start. Background work or an unknown work reading has two hours from the latest foreground activity or start. A failed status request is retried and never interpreted as proof of inactivity.

Only enable automatic stops for a backend whose activity reports distinguish execution from passive viewing. Stopping depends on the engine and provider being reachable. Configure provider spending limits separately.

## Repair and restore

In the selected computer's card, choose **Recover** to check its original disk and latest saved snapshot. Review the computer and the action before confirming. Repair restarts compute on the original disk and may interrupt work or incur charges. Restore is available when the provider confirms the original disk is missing and has a completed snapshot for this computer. It restores that snapshot's files and leaves compute stopped. Changes made after the snapshot are absent. Chat and other computers are kept independently.

A review expires after five minutes. It applies to one workspace, computer, provider installation and lifecycle generation. Changing the computer or the reviewed snapshot requires a new review. If recovery cannot finish, use **Stop** to fence off that recovery before checking again.

### Optional recovery driver operations

Set `CHAUSAR_REMOTE_COMPUTER_RECOVERY=1` on the engine only for a driver that implements both operations below. Existing drivers continue to support their ordinary power and file operations. Snapshots are created and stored by the provider.

| Operation | Additional input | Response |
| --- | --- | --- |
| `inspect_recovery` | | `recovery` or `unsupported` |
| `recover` | `generation`, `recovery_id`, `condition`, `action` (`repair` or `restore`) | `recovery`, `recovery_conflict` or `unsupported` |

A `recovery` response includes a `recovery` object containing the exact `target`, ordinary `status`, booleans `repair_supported` and `restore_supported`, and an optional `latest_snapshot` with an immutable `id` and Unix-millisecond `saved_at`. Report the latest completed, restorable snapshot from this target's disk and immutable owner. A snapshot ID must never refer to different data. `disk_revision` identifies the physical incarnation of the original disk and stays the same across repairs. Report it for an existing disk and advance it when a disk is replaced or restored. Report both `phase: "missing"` and a null disk revision only after confirming the original durable disk is absent, including detached disks. Lookup failures must fail the call. IDs are opaque stable components of up to 128 ASCII letters, digits, underscores, hyphens or dots, with no leading dot.

Before changing anything, the driver must atomically compare the `condition` to the same target's actual lifecycle generation, phase and disk revision, and, for restore, the exact latest saved snapshot ID and saved time. It must reserve the new, strictly higher generation, sharing the same ordering fence with starts and stops. Repair must keep the same disk incarnation and return it running at the requested generation. Restore must install the reviewed snapshot as the original logical disk only if the disk is still absent. Reject existing disks, even detached ones, and preserve the snapshot. Return the restored disk stopped at the requested generation. Never change ownership or touch another disk. Return `recovery_conflict` only when the operation made no changes, and `unsupported` only before changing anything.

Persist `applied_recovery_id` with the applied generation and return it in `recover` and subsequent `inspect_recovery` responses at that generation. Finish or safely reconcile interrupted work. Repeat delivery of the same recovery ID and generation must have the same outcome and never repeat an already applied mutation. A newer lifecycle generation must fence any delayed work before it can change the disk or start compute. Chausar checks for applied recovery after a lost reply and does not repeat an uncertain dispatch.
