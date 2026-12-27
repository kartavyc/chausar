---
id: first-questions
title: The first questions
channel: email
audience: client
purpose: Sent when a person has agreed. Asks the onboarding questions in the letter itself; their answer is read, checked in code and shown back to them.
subject: "Five questions before we look for you"
approval: always
variables: [fields, params]
---
Hello {{ fields.name }},

Thank you. Please answer these in a reply, in your own words. Short is fine.

1. Which jobs do you want, by their usual names? One to three.
2. Where could you work? Cities, or from home.
3. Where do you work now? We ask so that we can keep away from them. Write "nowhere" if you are between jobs.
4. What is your employer's web address?
5. What have you done that a new employer should know? Two to six plain sentences, with the figures you are sure of.

Please write only what is true. We use your sentences as they are, and you may be asked about every one of them in an interview.

Do not send us passwords, identity numbers or bank details. We never need them.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
