---
id: month-for-approval
title: The month's posts, for the shop's yes
channel: email
audience: client
purpose: Every post of the month in full, so the shop can say yes to the whole month or name what to change. Each post is shown with the exact words, its picture, its day and where it goes.
subject: "Your posts for {{ month(month) }}: please read and say yes"
approval: always
variables: [fields, params, posts, month, planned, waiting]
---
Hello {{ fields.contact_name? }},

{{ planned }} posts are planned for {{ month(month) }}. This letter shows {{ len(posts) }} of them, written and exactly as they would go out. Nothing is posted until you say yes.
{{#if len(waiting) > 0}}
The other {{ len(waiting) }} still wait for a picture of your own, so they are not in this letter:
{{#each waiting}}- {{ date(item.fields.day) }}, {{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}: {{ item.fields.topic }}
{{/each}}{{/if}}
{{#each posts}}
{{#if item.fields.channel == 'instagram'}}Instagram{{else}}Facebook{{/if}}, {{ datetime(item.fields.publish_on) }}
Picture: {{ item.fields.picture_name }}
Picture description: {{ item.fields.alt_text }}
Words: {{ item.fields.text }}
{{/each}}
{{#if fields.offer_now}}The offer we quote, where a post carries it, is: {{ fields.offer_now }}.{{/if}}

To say yes to all of the posts above, reply "yes". To change one, reply with its day and what you would like instead. A post you change is shown to you again before it goes. If you change your mind later, tell us, and the posts it touches come back to you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
