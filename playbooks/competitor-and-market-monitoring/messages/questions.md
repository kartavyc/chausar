---
id: questions
title: Starting questions to a client
channel: email
audience: client
purpose: The few things needed before the first brief, asked once, each with the reason.
subject: "Before we start the brief for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for saying yes. Before the first brief, please reply with these.

1. Who reads the brief and says what to do about it? We send it to one person.
2. Which decisions should it help with, for example a price change, a new product or an opening? We choose what to show first from your answer.
3. Which rivals should we watch, up to {{ params.max_competitors }}? Give each one's name and its website. If there is another firm with a similar name that is not your rival, name that too, so we do not mix them up.
4. Is any of them a company whose shares are traded? Tell us, so the brief says plainly that it is not advice on its shares. We do not write briefs meant to guide buying or selling shares.
5. Your business address and your state, and your GSTIN if you have one. They are printed on our invoice.

Please give us only what is public. We will not ask a rival's staff anything, sign in to any page or join a private group, so there is nothing to send us for that.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
