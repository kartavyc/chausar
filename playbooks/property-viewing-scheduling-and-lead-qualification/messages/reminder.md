---
id: reminder
title: Private viewing reminder
channel: email
audience: client_customer
purpose: Remind the recipient of the time of the private visit and let them request a change.
subject: Your viewing appointment
approval: always
variables: [fields]
---
Hello,

This is a reminder of your viewing on {{ datetime(fields.starts_at) }} (India time).

If you need to change the time, cancel, or arrange a more accessible way to meet, reply to this email. Your broker can confirm the meeting point directly with you.

Reply STOP if you would like these emails to end.
