---
id: waiting-for-yes
title: A nudge about the month's list
channel: email
audience: client
purpose: A single short reminder that the month's list is waiting for the shop's yes, with the day of the first post that has not got it.
subject: "Your posts are waiting for your yes"
approval: always
variables: [fields, params, first]
---
Hello {{ fields.contact_name? }},

Your posts for this month are written and waiting for you. The first one that has not got your yes is planned for {{ datetime(first) }}.

If you have not had time to read them, reply "yes" to the letter we sent, or tell us what you would like changed. A post that has not got your yes by its day is not posted, and the month's report will say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
