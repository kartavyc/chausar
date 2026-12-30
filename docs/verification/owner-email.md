# Check an owner’s mailbox on the desktop

Use fictional mailboxes and the local mail server supplied by the tests. Do not
enter real credentials or send a message to an outside account.

| Owner task | What to verify | Evidence |
| --- | --- | --- |
| Connect a business mailbox | Look up only the domain on request. Show the suggested mail hosts and ports for review. Preserve manual settings when the lookup fails. Ignore replies that arrive after an edit. | [Setup](../../ui/tests/e2e/mail-lookup.spec.ts) and [domain lookup](../../crates/connect/src/mail_autoconfig/tests.rs) |
| Read an original message | Keep plain text available. Ask the original account for formatting on demand. Show passive text and embedded pictures. Refuse changed parts, unavailable accounts and lost access. | [Mailbox tests](../../crates/connect/src/adapters/mail/attachment/tests/preview.rs) and [desktop view](../../ui/tests/e2e/inbox-formatted-mail.spec.ts) |
| File future invoices | Review the mailbox, sender or domain and destination folder. The November invoice stays in place. The December invoice moves once. After stopping the rule the January invoice stays in the inbox. | [Filing on desktop](../../ui/tests/e2e/mail-filing.spec.ts) and [mailbox checks](../../crates/engine/tests/imap_folders.rs) |
| Copy someone on a new letter | Keep the attachment version, sender and exact To and Cc lists together through review. A lost acknowledgement requires checking the outcome. | [New email](../../ui/tests/e2e/mail-cc.spec.ts) |
| Include the people already copied | Reply all adds eligible visible addresses from the latest incoming IMAP message. Turning it off preserves addresses entered by hand. Check the final list before confirming. | [Reply all](../../ui/tests/e2e/mail-reply-cc.spec.ts) |
| [Resume an unfinished reply](../guides/mail-reply-recovery.md) | Wait for local save, restart and open the same thread. Check Cc and the file version. A second window, a saved draft or a newer message must not replace work or send anything. | [Engine restart and conflicts](../../crates/connect/tests/mail_recovery.rs), [editor checks](../../ui/tests/unit/inbox-mail-recovery.test.tsx) and [mailbox inspection](../../ui/tests/e2e/inbox-mail-inspection.spec.ts) |
| Change shared wording | Ask to rename or remove a saved reply or clear a signature. Confirm one change at a time. A changed mailbox or a manual edit invalidates an older approval. Sending is a separate decision. | [English and Hindi requests](../../ui/tests/e2e/agent-mail-wording.spec.ts) and [maintenance](../../crates/connect/tests/reply_change/maintenance.rs) |

## Limits

The Cc controls here are for the host owner on an IMAP mailbox. Older messages
that lack a stored list of visible recipients support entering addresses manually.
A reply cannot reconstruct those recipients from message text. New messages and
replies allow at most 50 recipients including the primary address.

Lookup starts with the domain’s own HTTPS settings and then the Mozilla
directory. If those sources do not give a usable pair, Chausar asks Google
Public DNS about the domain’s incoming and outgoing mail services (SRV).
A mail exchanger (MX) can identify a provider to look up in the directory.
Chausar never assumes that the exchanger is a login server. Only the domain
is needed. Review both suggested servers before accepting them.

The [resolver checks](../../crates/connect/src/mail_autoconfig/dns/tests.rs)
use fictional DNS answers. The [desktop checks](../../ui/tests/e2e/mail-lookup.spec.ts)
cover disclosure, late results and preservation of manual settings. Repeat
with an independent test domain and mailbox before relying on delivery.

Formatted mail is a reading view. It supports basic layout, emphasis and
embedded PNG, JPEG and WebP pictures. External images, active links, scripts
and forms stay inactive. The app does not try to reproduce the full sender layout.

Only the owner can set filing rules. A match on the exact sender wins over
a domain rule. If the folder is replaced or the owner changes a rule during
a lookup, the old move cannot proceed. An uncertain result requires checking
the mailbox before moving a message again.
