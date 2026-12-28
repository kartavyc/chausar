---
id: first-reply
title: First reply about a website health check
channel: email
audience: prospect
purpose: Answer a request or accepted partner introduction and gather the two facts needed to scope a repair.
subject: "Website search health check for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.origin_kind == 'referral'}}Your website partner passed on your permission for me to write about {{ fields.site_root }}.{{else}}Thanks for asking about the search health of {{ fields.site_root }}.{{/if}}

Which page matters most to an enquiry today, and did anything change on the site around the time you noticed the problem? Please also tell me who can approve and release an edit. A page address and a short description are enough for this first reply. Keep passwords and client records in your own systems.

For a scoped repair we list the exact changes, review them with your operator and check the same pages after release. You receive the observations and any work that still needs attention.

{{ params.desk_name }}

If you would prefer to hear no more about this, reply stop.
