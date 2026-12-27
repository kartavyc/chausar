---
id: questions
title: Starting questions to a client
channel: email
audience: client
purpose: The few things needed before the first bid is opened, asked once, each with the reason.
subject: "Before we open your bid, for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for saying yes. Before we open the first bid, please reply with these.

1. Who handles the bid and signs it? We write to one person.
2. What is the firm's name exactly as it is on your registration and GST papers? We compare it with the name on every document, because a bid in which two names appear is turned away.
3. Your business address and your state, and your GSTIN if you have one. They are printed on our invoice.

Please do not send a digital signature certificate, a password or a portal login. You keep those, and you sign and upload the pack yourself.

When you are ready, send the bid's number, the day it closes and its text, and we will write you the checklist.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
