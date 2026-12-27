---
id: welcome
title: Welcome
channel: email
audience: client
purpose: Welcome a client and ask the onboarding questions.
subject: "Welcome to {{ params.business_name }}"
approval: always
variables: [fields, params]
---
Hello,

Please reply with your shop's name, your email, whether you want the monthly plan or the pilot, and which mailbox to use.

Regards,
{{ params.business_name }}, writing from {{ params.desk_mailbox }}
