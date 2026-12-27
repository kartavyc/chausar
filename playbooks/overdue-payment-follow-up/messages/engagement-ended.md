---
id: engagement-ended
title: The engagement has ended
channel: email
audience: client
purpose: Confirms to a client that the follow-up has stopped, and says exactly what was removed and what is kept, filled from the answers of the steps that removed it, and how to withdraw our access to their mailbox.
subject: "Your follow-up has ended"
approval: always
variables: [fields, params, mailboxes, erased, forgot, inbox]
---
Hello {{ fields.contact_name? }},

As agreed, we have stopped the follow-up for {{ fields.business_name }}. No more reminders will be sent, and every invoice still open has been closed on our side.

What we have removed:

- The names and email addresses of your customers' contacts on {{ len(erased.erased) }} invoices, with {{ erased.cleared.history_entries }} earlier versions of them, and the list of contacts you allowed us to write to.
{{#each forgot.by_about}}{{#if item.type == "od_invoice"}}- The {{ item.messages }} reminders we sent to your customers about those invoices: who they went to, every subject and text, and every reply with what we read from it.
{{/if}}{{/each}}{{#each forgot.by_about}}{{#if item.type == "od_client"}}- {{ item.messages }} of our own letters to you about those invoices, and any replies to them, because they named your customers' contacts.
{{/if}}{{/each}}{{#if inbox.threads > 0}}- Our inbox's own copy of those {{ inbox.threads }} conversations, {{ inbox.messages }} messages in all, counting replies.
{{/if}}
What we still hold, and why:

- Your own details: your name and email address, what you agreed with us and the answers you gave, and our other letters, weekly reports and invoices to you. Our invoices to you stay in our accounts for {{ params.accounts_kept_years }} years. Nothing removes the rest by itself; if you would like it removed, reply to this letter.
- The invoice numbers, amounts, dates and your customers' business names, with the payments recorded against them. Our invoices to you were worked out from them, so we keep them with our accounts for {{ params.accounts_kept_years }} years.
- For each set of reminders, its dates, how many were sent and how it ended, with nothing that says who they went to. Our figures and sending limits go by these.
- Anyone who asked us not to write to them stays on our do-not-contact list, because the same person may also owe someone else we work for.
{{#each inbox.kept}}{{#if item.why == "It is a group chat, shared with other people."}}- A group conversation in our inbox that other people share. It is left as it is.
{{/if}}{{/each}}{{#if len(forgot.not_touched) > 0}}- {{ len(forgot.not_touched) }} reminders whose delivery we cannot yet confirm. They are left whole until we know.
{{/if}}- Backups of our workspace made before today still hold what was removed until they are replaced. We keep the last seven daily backups, and each new one replaces the oldest, so on a day our computer is off nothing is replaced.

Your mailbox: {{#if len(mailboxes) == 0}}we have disconnected it from our workspace.{{else}}we are disconnecting it from our workspace.{{/if}} You can also withdraw our access yourself at any time. For a Google account, open myaccount.google.com/linkedapps, choose "Access to your Google Account", then us, then "See details" and "Remove access", and confirm. For a Microsoft or work mailbox, remove us from the apps that can use your account, or ask whoever manages your email. The reminders we sent and the replies to them stay in your mailbox; they are yours.

Thank you for working with us.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
