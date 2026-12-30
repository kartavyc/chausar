# Finish an email reply after restarting Chausar

When you reply in Inbox on the computer running Chausar, pause until you see **Saved on this computer. Nothing sent.** Open the same conversation with the same owner login to pick up where you stopped. Check the sender, recipient, Cc, subject and files before sending.

## Keep more than one version

1. After the save finishes, open **Local drafts**. Enter a name such as “Bulk order” and choose **Save name** to label the current reply.
2. Enter a different name and choose **New draft**. The editor starts empty. Add any Cc addresses and choose files for this version separately. Chausar saves changes as you type.
3. Open **Local drafts** to compare names, previews, dates, times, file counts and Cc indicators. Choose **Continue** beside the reply you want. A fresh window opens the most recently saved reply. Check the full text, addresses and file versions in the editor.
4. To remove one version, choose **Discard** beside its name and confirm the preview. Other local drafts and the mailbox copy stay in place.

**Save as draft** moves just the current version into Inbox for review. A failed send can also leave that message in the outbox. Check its status there before trying again. A queued or uncertain send can pause access to local drafts until delivery is resolved.

## Keep the words when a file or mailbox changes

- For a saved local reply, open **Local drafts**, give the copy a new name and choose **Copy text only**. The original keeps its file versions and Cc. If another window changed that draft, choose **Check again** and review it first.
- For a draft in Inbox, choose **Review draft** or **Review files**. If the mailbox or recipient changed, check the addresses shown for the new reply before choosing **Copy text only**. Leave the original draft alone if you want to return to its mailbox.
- For a mailbox draft with missing files or an earlier email, open **Mailbox draft** from an empty reply. Choose **Copy text only** to leave the mailbox copy intact. You can create an empty named draft first if you already have a reply open.

The new reply uses the current conversation. Check the sender, recipient and subject, add any Cc addresses and choose each file again. Copying sends nothing.

## Save a copy in your mailbox

For a connected IMAP account, choose **Mailbox draft**. Check the mailbox, recipients, subject, message and files. Saving copies the reviewed text and selected attachments to the mailbox. It sends no email. The local name stays on this computer. Switching, saving or discarding local versions leaves the mailbox alone.

There is one Chausar mailbox draft for the conversation. Before replacing it, compare the current copy with the proposed reply. Check which files you are keeping. A replacement without files removes the existing attachments. If the original files are unavailable here, open the draft in your email app to keep them.

If the draft or a selected file changed, review it again. If Chausar cannot confirm a save, check the Drafts folder in your email app before taking another action. Sending a reply later leaves the mailbox copy in place.

## Changes and conflicts

- **Discard reply** asks first. If removal fails, keep the window open and choose **Check again**. Deleting all the text also clears an unnamed plain reply when the change is saved. A named draft stays until you discard it or move it to the outbox. A reply with Cc, a subject or files may still contain information.
- If two windows edit one reply, the first confirmed change wins. The other window keeps your typing. Choose **Check again**. If the versions differ, save your work as a separate draft or discard your local edits to see the other reply. Chausar does not merge them.
- A new message requires another review. Check any new recipients and remove or replace files that changed. Chausar remembers the exact files you picked, including their versions. It does not make copies of the files.
- If saving fails, leave the window open. Try **Check again** or **Save as draft** when available. Only a confirmed save survives a crash. Chausar normally starts saving 650 milliseconds after you stop typing.

## Limits and privacy

This covers direct replies in connected Mail, Gmail and Outlook conversations on the local owner's desk. New letters, paired devices, other logins, shared accounts on another computer and non-email channels do not use this recovery. The existing in-memory list still holds at most 32 active email editors per login. Each eligible conversation has its original working copy and room for 20 additional named drafts per login. Names can have up to 60 characters. The saved editor data must fit in 256 KiB, including file details. Undo history and microphone audio are excluded.

Chausar seals the contents in its local vault. The recovery record stays on this computer when a workspace moves. The browser does not store reply text or file details in preferences. A different login cannot resume the reply. Changing or disconnecting the mailbox, changing the recipient, removing the conversation or opting out can erase recovery. Save a reviewed draft before changing accounts. A backup of the entire engine home can contain earlier sealed data.

## Implementation and local checks

The host owner's `inbox.thread` response supplies a mailbox and route fingerprint in `mail_edit`. Its `mail_sender` identifies the provider account, address, update time and mailbox binding for comparison with the connection list and saved IMAP drafts. The UI derives a separate login fingerprint from its current credential. It uses direct operation calls outside the query cache. The engine checks host access, workspace, account, recipient, thread and conversation revision on each call.

- `inbox.mail_recovery` reads the selected version, its working copy and the private list of previews. It creates no rows.
- `inbox.keep_mail_reply` compares the selected draft’s expected version inside a write transaction. An omitted reply clears the sealed value and leaves an empty generation to reject late writes. Saved and discarded outbox entries participate in the version even when they do not change the conversation revision. For a text-only copy, `copy_text_from` names the source version. The engine checks the exact text, current conversation, unused named destination and absence of other copied fields in the same transaction.
- `inbox.draft` and `inbox.send` accept an optional `mail_recovery` version. The engine checks it and removes that working copy in the same transaction that creates the outbox entry. Ordinary routing, approval, file, Cc and delivery checks still apply.

The synthetic kernel tests are in `crates/connect/tests/mail_recovery.rs`. The editor tests are in `ui/tests/unit/inbox-mail-recovery.test.tsx`. Neither needs a live mailbox.

If Chausar detects a restored backup, it discards unfinished working copies before reopening the workspace. An older copy might describe a reply that was already sent or discarded. Use **Save as draft** for work you plan to keep. An ordinary restart still recovers confirmed edits.
