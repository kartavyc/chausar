---
id: reply-drafts
title: "Draft replies for you to read and post"
channel: email
audience: client
purpose: "One letter a day listing every new review with the draft reply for it, for the owner to change, approve and post from their own profile. A review that names a private matter has only a plain thanks and a note to write their own words."
subject: "{{ fields.name }}: draft replies to {{ len(reviews) }} {{#if len(reviews) == 1}}review{{else}}reviews{{/if}}"
approval: always
variables: [fields, params, reviews]
---
Hello {{ fields.contact_name? }},

Under each review you sent us there is a draft reply. Nothing has been posted. Please read it, change it as you like and post it from your own profile, then tell us the day you posted it, or tell us what to change, or that you want no reply.

{{#each reviews}}Review by {{ item.fields.reviewer }}, {{ item.fields.stars }} {{#if item.fields.stars == 1}}star{{else}}stars{{/if}}

They wrote: {{ item.fields.review_text }}

{{#if item.state == 'held'}}Please write this one in your own words. {{ item.fields.hold_reason }} A plain thanks that confirms nothing, if you want a start:{{else}}Draft reply:{{/if}}

{{ item.fields.draft }}

{{/each}}Replies are public. Please keep out of them any number, any health or treatment detail, and anything that says who came on which day.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
