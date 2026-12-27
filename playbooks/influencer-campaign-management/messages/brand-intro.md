---
id: brand-intro
title: "First note to a brand"
channel: email
audience: prospect
purpose: "One personal note to a brand found by the weekly search, saying how its address was found and offering to run a small creator campaign for it. Sent once per brand, ever."
subject: "A small creator campaign for {{ fields.business_name }}?"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.business_name }} through {{ fields.found_through }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that plans and runs creator campaigns for local and online brands: a handful of creators, one launch, sale or festival, agreed in writing and followed to the end.

If you have been meaning to work with creators but have no one to find them, agree terms, chase drafts and collect the figures, that is the part we take over. You keep the say on who is asked and on every draft before it goes live.

If you would like to hear how it would work for {{ fields.business_name }}, reply with a line on what you would want to promote and roughly when. If the timing is wrong, that is fine too.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

This is the only note we will send you unless you reply. If you would rather not hear from us at all, reply "stop".
