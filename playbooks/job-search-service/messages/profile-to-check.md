---
id: profile-to-check
title: Their profile, to check
channel: email
audience: client
purpose: Shows the person every line the desk holds about them and asks whether it is right. Papers are written only from a profile they said yes to.
subject: "Is this you? Please check your profile"
approval: always
variables: [fields, params, lines]
---
Hello {{ fields.name }},

This is everything we would use to look for jobs and write your papers:

{{#each lines}}- {{ item.text }}
{{/each}}
Please read it slowly. If all of it is true and nothing important is missing, reply directly to this email with "yes".

If a line is wrong or missing, tell us which and how it should read. We will change it and show it to you again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
