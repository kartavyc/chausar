---
id: first-reply
title: Reply to a permissioned website care inquiry
channel: email
audience: prospect
purpose: Confirm the introduction and ask whether the owner wants to scope monthly care.
subject: "Website care for {{ fields.site_label }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.origin_kind == 'referral'}}You agreed that your web partner could introduce us about upkeep for {{ fields.host_key }}.{{else}}Thank you for asking about upkeep for {{ fields.host_key }}.{{/if}} I can help you work out whether routine care fits the site.

Could you tell me who controls WordPress and hosting, whether you have a staging copy, and when someone last tested a restore? A short note is enough. Please keep passwords, recovery codes and customer form submissions out of the reply.

If you want to stop hearing from us, reply stop.

{{ params.desk_name }}
