---
id: creator-brief
title: "The brief, once terms are agreed"
channel: email
audience: prospect
purpose: "Sent after a person has recorded the creator's agreement. The brief creators work from, the dates, the ad label and what to send back, with the product shipping question."
subject: "Your brief for {{ campaign.name }}"
approval: always
variables: [fields, params, campaign, creator, deliverables]
---
Hello {{ creator.name? }},

Thank you; your agreement is recorded. This is the brief for {{ campaign.name }}.

What the post should show and say:
{{ campaign.brief }}

You may say:
{{ campaign.claims_ok }}

Please do not say:
{{ campaign.claims_not_ok }}

Hashtags: {{ campaign.hashtags? }}
Promo code: {{ campaign.promo_code? }}
Link: {{ campaign.link? }}
Ad label on every post: {{ campaign.disclosure_label }}

Your posts and dates:
{{#each deliverables}}- {{ item.fields.label }}: draft to us by {{ date(item.fields.draft_due_on) }}, live on {{ date(item.fields.due_on) }}.
{{/each}}
For each draft, reply to this thread with the caption in the email and a link to the video or image. The brand answers in the time it has told us, and we will pass its changes on.

Please reply with the address the product should be sent to, so we can arrange it. We use it only to send the product.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
