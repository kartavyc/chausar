# Finish an email reply after restarting Chausar

When you reply in Inbox on the computer running Chausar, pause until you see **Saved on this computer. Nothing sent.** Open the same conversation with the same owner login to pick up where you stopped. Check the sender, recipient, Cc, subject and files before sending.

- **Save as draft** puts a separate message in Inbox for review. Automatic saving never sends mail, starts an approval or uploads to the mailbox's Drafts folder.
- **Discard unsaved reply** asks first. If removal fails, keep the window open and choose **Check again**. Deleting all the text also clears a plain reply when the change is saved. A reply with Cc, a subject or files may still contain information.
- If two windows edit one reply, the first confirmed change wins. The other window keeps your typing. Choose **Check again**. If the versions differ, save your work as a separate draft or discard your local edits to see the other reply. Chausar does not merge them.
- A new message requires another review. Check any new recipients and remove or replace files that changed. Chausar remembers the exact files you picked, including their versions. It does not make copies of the files.
- If saving fails, leave the window open. Try **Check again** or **Save as draft** when available. Only a confirmed save survives a crash. Chausar normally starts saving 650 milliseconds after you stop typing.

## Limits and privacy

This covers direct replies in connected Mail, Gmail and Outlook conversations on the local owner's desk. New letters, paired devices, other logins, shared accounts on another computer and non-email channels do not use this recovery. The existing in-memory list still holds at most 32 active email editors per login. Each eligible conversation has one private recovery copy per login. The saved editor data must fit in 256 KiB, including file details. Undo history and microphone audio are excluded.

Chausar seals the contents in its local vault. The recovery record stays on this computer when a workspace moves. The browser does not store reply text or file details in preferences. A different login cannot resume the reply. Changing or disconnecting the mailbox, changing the recipient, removing the conversation or opting out can erase recovery. Save a reviewed draft before changing accounts. A backup of the entire engine home can contain earlier sealed data.

## Implementation and local checks

The host owner's `inbox.thread` response supplies a mailbox and route fingerprint in `mail_edit`. The UI derives a separate login fingerprint from its current credential. It uses direct operation calls outside the query cache. The engine checks host access, workspace, account, recipient, thread and conversation revision on each call.

- `inbox.mail_recovery` reads the current version and optional working copy. It creates no rows.
- `inbox.keep_mail_reply` compares the expected version inside a write transaction. An omitted reply clears the sealed value and leaves an empty generation to reject late writes. Saved and discarded outbox entries participate in the version even when they do not change the conversation revision.
- `inbox.draft` and `inbox.send` accept an optional `mail_recovery` version. The engine checks it and removes that working copy in the same transaction that creates the outbox entry. Ordinary routing, approval, file, Cc and delivery checks still apply.

The synthetic kernel tests are in `crates/connect/tests/mail_recovery.rs`. The editor tests are in `ui/tests/unit/inbox-mail-recovery.test.tsx`. Neither needs a live mailbox.

If Chausar detects a restored backup, it discards unfinished working copies before reopening the workspace. An older copy might describe a reply that was already sent or discarded. Use **Save as draft** for work you plan to keep. An ordinary restart still recovers confirmed edits.
