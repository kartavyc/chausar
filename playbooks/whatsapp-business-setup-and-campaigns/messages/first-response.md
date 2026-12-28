---
id: first-response
title: Reply to a shop about WhatsApp Business setup
channel: email
audience: prospect
purpose: First response to an owner who requested a setup discussion.
subject: "WhatsApp Business setup for {{ fields.shop_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

{{#if fields.source_kind == 'introduction'}}Thank you for asking your contact to put us in touch about WhatsApp Business.{{else}}Thank you for asking about WhatsApp Business for {{ fields.shop_name }}.{{/if}} I run {{ params.desk_name }}.

Which questions take the most time at your counter? It helps to know who answers the shop's chats, whether the same number will stay in use and how customers choose to hear about offers. A blank copy of the signup wording is enough for our first conversation. Please keep the customer list and your sign-in details on your own systems.

I'll use your answers to suggest a workable setup and tell you what I'd need to prepare it. Reply stop if you prefer no further email about this.

{{ params.owner_name }}
