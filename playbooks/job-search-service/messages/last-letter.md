---
id: last-letter
title: The last letter
channel: email
audience: client
purpose: Sent when a person has stopped. Says what is erased, what is kept and for how long, before it is done.
subject: "We have stopped, and what happens to your details"
approval: always
variables: [fields, params]
---
Hello {{ fields.name }},

We have ended your job search service. No more jobs are looked for, and nothing more is sent to any employer.

Once this letter has left we erase your profile, your answers, the papers we made, the list of jobs and our letters to each other from our system. If you want to keep your CV and letters, save them from your mail now.

{{#if not empty(fields.fee_agreed_on)}}What stays is your invoice with your name and address, because our accounts are kept for {{ params.accounts_kept_years }} years.
{{/if}}Also kept is a one-way mark of your address, so that we never write to you again by mistake. Nobody can read your address from it. Copies in backups go when the backups are replaced.

If you connected your mailbox with us, I am disconnecting it today. You can also take our access away yourself in the security settings of your mail account.

Thank you for trusting us with this. I wish you well.

{{ params.owner_name }}
{{ params.business_name }}
