---
id: intake-request
title: CRM export and steward intake
channel: letter
audience: client
purpose: Request source authority, ownership evidence and a tested backup.
subject: "What we need before we open your contact export"
approval: always
variables: [fields]
---
Hello {{ fields.company }} team,

Before sharing a file, please name the CRM steward who can approve the cleanup, and tell us how the cleaned data will be used. Send the reference for your written instructions and the backup your CRM administrator has tested restoring. Also confirm the source row count and the fingerprint for the exact file you approve.

For this project, the CSV projection needs the original record ID, the person key if your team uses one, the assigned CRM owner ID, name, email, phone, contact restriction, hold status and creation date. Leave unverified person keys or owners blank and use unknown for an unverified contact status. Please retain the full export and activity associations separately so you can restore them if needed.

Use the private file channel we agreed. Keep CRM passwords, private notes and unrelated columns out of the projection. We can help map your export before you approve the file.
