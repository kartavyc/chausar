---
id: adult-reply
title: Reply to an invited adult enquiry
channel: email
audience: prospect
purpose: Respond once to a tutor or centre coordinator who asked about reporting.
subject: "Progress reports for {{ fields.centre_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.coordinator }},

Thank you for inviting us to discuss progress reports for {{ fields.centre_name }}. We can start with one subject and a single reporting month. Your educator checks the lessons, observations and any marks before approving each report. Your centre then shares it privately with the guardian you verified.

Could you tell us approximately how many reports you usually write, who could review them, and whether your tutors already keep dated notes? Please leave names, marks and guardian contact details out of this reply. We can show you an example with invented data.

{{ params.desk_name }}

If you would prefer us to close the enquiry, reply “stop”.
