---
id: pictures-needed
title: Pictures needed for planned posts
channel: email
audience: client
purpose: Asks a shop for the pictures that planned posts still lack, naming each post by its day and topic.
subject: "We need pictures for {{ fields.name }}"
approval: always
variables: [fields, params, posts]
---
Hello {{ fields.contact_name? }},

These posts are planned, but we do not have a picture of your own for them yet:
{{#each posts}}- {{ datetime(item.fields.publish_on) }}, {{ item.fields.topic }}
{{/each}}
Please send a picture for each, and tell us whether anyone who can be recognised in it agreed to be shown. We do not use pictures from anywhere else, so a post without one is not posted.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
