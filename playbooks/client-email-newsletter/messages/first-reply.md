---
id: first-reply
title: Reply about a newsletter pilot
channel: email
audience: prospect
purpose: Reply once to a business that requested contact about a pilot.
subject: "A newsletter pilot for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

{{#if fields.source_kind == 'introduction'}}Thank you for asking your introducer to put us in touch about a newsletter.{{else}}Thank you for asking about a newsletter for {{ fields.business_name }}.{{/if}} I run {{ params.desk_name }}.

A first edition starts with one useful story and the people who asked to receive updates like it. If you have an issue in mind, please tell me what readers should take away, roughly how many people signed up for updates, and how the signup was recorded. You can leave the contact file in your email platform.

I can then tell you whether a pilot fits and what we'd need from you to make it. If you want no more email about this, reply stop.

{{ params.owner_name }}
