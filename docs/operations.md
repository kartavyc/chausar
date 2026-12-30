# Running the engine

## The engine key

Secrets (`Vault`) are sealed with AES-256-GCM, a fresh random 96-bit nonce per value, under one
256-bit key per home. Where the key lives is chosen by `CHAUSAR_KEY`:

| `CHAUSAR_KEY` | Key lives in | Use it for |
|---|---|---|
| `keychain` | macOS Keychain, Windows Credential Manager, Linux Secret Service (`linux-keyring` feature) | desktops |
| `file` | `<home>/engine.key`, mode 0600, refused if group or others can read it | servers, containers, tests |
| unset | whatever `<home>/key.json` recorded; for a new home, `file` if the home is under the temporary folder or the machine is headless (CI, systemd, Linux without a Secret Service), else `keychain` | everything |

`key.json` holds the store and a short check value derived from the key (not the key). If the key
found does not match it, the engine refuses before decrypting or sealing anything, and says which
store the data was locked with.

### macOS prompts during development

The Keychain trusts an application by its code signature. Every development build and every
ad-hoc signed bundle has a new signature, so an item created by the engine itself would ask for
the login password after each rebuild. Builds without a stable Developer ID therefore reach the
Keychain through Apple's `/usr/bin/security` tool: the item's access list names that tool, whose
signature never changes, and there are no repeated prompts. The value is passed on stdin
(`security -i`), never on a command line. The trade-off is that any program running as this user
can read the item through the same tool: the same exposure as a 0600 key file.

Release builds signed with a Developer ID are compiled with `CHAUSAR_SIGNED_BUILD=1` and use the
Security framework directly (through the `keyring` crate), so only the signed Chausar can read the
key without asking.

### Moving a home to another machine

Backups record the key's check value but never the key. To move a home with its secrets, either
copy `engine.key` alongside it (file store) or re-enter passwords after restoring. See "Backup and
recovery" below for the steps.

That moves the whole home. One workspace moves differently (Settings > Data, or
`servers.move_workspace` between your own engines). Its file never holds secrets, sign-ins,
approvals, devices, Chausar's own Codex folder or links to this computer's folders. On the
other engine, connections need signing in again and folder links need making again. The
workspace arrives asleep until you switch on what you saw. See `docs/contracts.md`, "Moving a
workspace".

## Extra local servers

In the installed app, connect to This computer as the owner. Open Settings > This device >
Extra local servers. A server has its own data folder and runs on this computer alone.
Choose Workspaces on a running server to add a business or open an existing workspace.
Review the invitation for that one workspace in the private window. Save your work before
closing it. Closing the window ends that member session. Quitting Chausar stops the extra
servers. Start them again here when needed.

Choose Back up now with the private window closed. To review recovery, stop that server
and choose Check database. The manager offers the last checked backup made here for
that server while it is still available. Restore checks its contents, keeps the replaced
data separately and checks the restored database before you start it. If the original
database is too damaged to check workspace moves, restore can fail. Keep the whole folder
for recovery. For a missing folder, reconnect the drive or put the original folder back
in its numbered location under `<home>/desktop-engines/`, then refresh the list.

Put away keeps a stopped server, its number and its files. Bring back makes it available
again without starting it. Both actions leave This computer and all other servers alone.

## Backup and recovery

### What is in a backup

A backup is one folder, `<home>/backups/chausar-<ms>/`. It holds:

- `chausar.sqlite`: a consistent copy of the database, every workspace in it, made while the
  engine runs. Saved passwords inside stay sealed with the engine key.
- `data/`: the files the database names. `files/` (every workspace's files and folders),
  `blobs/` (every earlier version of them), `content/blobs/` (pictures, video, sound and renders),
  `inbox/` (attachments of messages) and `voice/kept/` (recordings kept on purpose).
- `files.list`: every file in `data/` with its size, time and SHA-256.
- `manifest.json`: the database's size and SHA-256, the schema, the key's check value, and the
  number of files, their bytes and the SHA-256 of `files.list`.

Not in a backup, on purpose:

- The engine key (`engine.key`, or the Keychain item) and `owner.token`. Keep the key safe
  separately; without it, saved passwords in a backup have to be entered again.
- Sign-ins: `programs/` (Chausar's own Codex folder and other programs' accounts) and `browser/`
  (the browser's profiles), plus saved browser sign-ins from the engine vault. Sign in again after moving
  to a new computer or restoring a backup.
- Downloaded tools (`content/tools`: ffmpeg and the whisper model). They are fetched again when needed.
- Working and temporary folders, logs, and folders you linked from elsewhere on this computer
  (Files > Linked): those stay where they are and are not copied.
- Symbolic links inside the files folder are left out and never followed, so nothing outside the
  home is read.

The database is copied first and the files right after it, so every file the database names is in
the backup. A file unchanged since the previous backup is taken from that backup (a clone on
macOS, a hard link elsewhere), never linked to the live file, so a backup costs little room.

### Where, and how many

In `<home>/backups/`. The engine makes one a day and keeps the last seven; one is also made just
before any backup is brought back from the app. Make one by hand in Settings > Backup and data >
Back up now, or with `chausar backup` (safe while the engine runs). `chausar backups` lists them.
When the disk has too little room the backup stops, says so, and leaves nothing behind; a backup
stopped part way is never listed.

### Checking one

Settings > Backup and data, open a backup, Check it. It reads the database and every file and
says which file is missing or changed. Bringing a backup back always checks it first, and refuses
a damaged or changed one without changing anything.

### Bringing one back

In the app: Settings > Backup and data, open a backup, Bring this back. Chausar makes a backup of
how things are now, stops, puts the backup's database and files in place and starts again. Go back
to how it was is offered afterwards.

By command, with the engine stopped:

```sh
chausar stop
chausar restore --latest            # or: chausar restore <backup folder>
chausar start
```

An unfinished Inbox reply survives a normal restart on the same computer. Backups omit these
temporary copies and the permission to choose an AI account automatically. Restoring even an
older backup clears both. Save a reply as a draft to include it in a backup. After restoring, review
the accounts again before enabling automatic selection.

What was there before (the database and the file folders) moves to `<home>/replaced/<ms>/` and is
kept for recovery. When the old database is readable, Chausar removes its saved browser sign-ins,
unfinished reply copies and automatic account selections. The step is written down first. If the computer stops part way, the next start
finishes it or puts everything back as it was.

A backup made before files were part of backups brings back the database only; the app and the
command say so before, and the files stay as they are now.

### When the database is damaged

On the desktop, Chausar stays in safe mode. Choose **Check database** in English or Hindi.
If the file is busy, close the other app and choose **Try again**. To wait, choose **Decide later**
and reopen the check from the menu bar. A restore interrupted by a shutdown finishes or rolls
back before the server can start.

For confirmed damage, choose **Recovery options** and **Check backups**. Chausar checks the
database and files and matches the backup to this profile's key record. Check the local date
and file count. Choose **Check older** for another copy, or **Review this copy** to see what
will change. Only **Restore now** replaces data across all local workspaces. The selected
backup stays in place and the old data moves to `<home>/replaced/`. Chausar checks the result
before reopening. If the profile cannot be matched or the workspace move history cannot be
read, keep the entire folder for recovery.

From the command line, the stopped engine reports the problem and the latest backup.
To use that copy, run

```sh
chausar restore --latest     # the damaged file is kept in <home>/replaced/
```

Only when there is no usable backup: `chausar recover --fresh` keeps the damaged file aside in
`<home>/damaged/` and starts with empty data.

### Moving to a new computer

1. On the old one: `chausar backup`, then copy that backup folder to the new computer, and, if the
   key lives in a file (`CHAUSAR_KEY=file`), `engine.key` and `key.json` with it.
2. On the new one, with Chausar installed and stopped: `chausar restore <copied backup folder>`.
   It checks the folder before it changes anything.
3. Put `engine.key` and `key.json` in the new home before the first start. Without the key,
   enter saved passwords again. Sign-ins (Codex, websites) are not in a backup, so sign in again.

### Keep a copy somewhere else

A backup on the same disk does not help when the computer is lost, stolen or its disk fails. Copy
a backup folder to another disk or computer from time to time:

```sh
cp -R <home>/backups/chausar-<ms> /Volumes/<other disk>/
```

Copy the whole folder, as it is, after `chausar backup` has finished (an unfinished one is named
`….partial` and is not a backup). To use the copy, `chausar restore /Volumes/<other disk>/chausar-<ms>`
checks every file against `manifest.json` first, so a copy that went wrong is refused rather than
brought back. Keep `engine.key` in a different place from the copies (a password manager), not
next to them.

## Forward audit events to a monitoring service

Audit forwarding is off by default. The owner can enable it from the engine host, check the
delivery position, or turn it off.

```sh
chausar audit-forwarding enable https://monitor.example/audit
chausar audit-forwarding status
chausar audit-forwarding disable
```

The receiver gets one JSON line per POST with an opaque `id`, a fixed `action` and a UTC timestamp
`at` in Unix milliseconds. The stream covers device pairing and access changes, directory and
account settings changes, team creation, and permission, approval and workspace creation events
from active, unheld business workspaces. It carries no record, actor or workspace identifiers,
private payloads, personal workspace activity, message content or credentials.

Chausar waits one minute after observing committed events before sending them in order. Forwarding
starts with events committed after opt-in. The cursor and retry schedule survive an ordinary
restart. Disabling clears the destination and delivery position after any in-flight attempt has
finished. Choosing a different destination requires disabling first. A detected backup restore
or engine copy requires a new opt-in.

Use an HTTPS endpoint without credentials, query parameters or a fragment. A loopback collector on
the engine host can use HTTP. Chausar connects directly, validates the resolved addresses,
and refuses redirects. The receiver should deduplicate by `Idempotency-Key`, which matches the
event `id`, return a 2xx only when it has accepted the event, and return other statuses only when
it has rejected it. Rejected deliveries retry with backoff up to an hour. When Chausar cannot
determine whether delivery happened, forwarding waits for the owner to check that event at the
receiver. Use the `uncertain_receipt` shown by status to inspect and settle it.

```sh
chausar call receipts.get '{"id":"<receipt-id>"}'
chausar call receipts.settle '{"id":"<receipt-id>","attempt":1,"happened":true}'
```

Use the actual receipt attempt and whether the receiver accepted the event. A confirmed receipt
advances the cursor, and a checked rejection lets Chausar retry with the same event ID.

## Programs Chausar starts

Every program the engine starts (terminals, git, the browser, the helpers behind computer control)
gets a cleared environment with only ordinary basics such as `HOME`, `PATH` and `LANG`
(`chausar_confine::env`), and no secret is ever passed on a command line.

An agent's terminal commands are confined to the workspace's folders and a private temporary
folder, with no network unless the owner agreed. One limit remains on macOS: a confined command
can still read the command line and environment of any other program running as the same user,
so never put a password or key in a command or an environment variable.
