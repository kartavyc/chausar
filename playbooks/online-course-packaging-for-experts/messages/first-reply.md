---
id: first-reply
title: A reply about a course pilot
channel: email
audience: prospect
purpose: Answer a requested introduction about an existing class.
subject: "A pilot for {{ fields.course_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.expert_name }},

I’m writing to the address you approved for a reply about {{ fields.course_name }}.

We help experts turn an existing class into a small self-paced module. A pilot starts with one skill you already teach. We prepare a learner guide with practice, an instructor answer and scoring guide, and a private handoff for you to check. You confirm the teaching and permission to use the source material.

Would you tell me which class already teaches the skill, what a learner should be able to do after the module, and where you would like to test it? A short description is enough for now. Please keep recordings, participant details and account access out of your reply.

Thanks,

{{ params.desk_name }}

If you’d rather end this conversation, reply “stop”.
