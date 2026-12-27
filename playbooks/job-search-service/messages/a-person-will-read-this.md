---
id: a-person-will-read-this
title: A person will read this
channel: email
audience: client
purpose: Sent when somebody is unhappy, asks for money back, or writes something only a person should answer. Says that a person has it, and nothing else.
subject: "Your message reached us"
approval: always
variables: [fields, params]
---
Hello {{ fields.name }},

Thank you for telling us. I am reading your message myself and will answer you personally. Until then nothing new is sent to any employer for you.

{{ params.owner_name }}
{{ params.business_name }}
