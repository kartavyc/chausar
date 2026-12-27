---
id: creator-invite
title: "First message to a creator"
channel: email
audience: prospect
purpose: "One polite first message to a creator at the business address they publish, saying how it was found, that it is paid work, what is asked and what is offered. Sent once per creator, ever, for any brand."
subject: "Paid collaboration with {{ campaign.brand_name }}?"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

I am {{ params.owner_name }} from {{ params.business_name }}, a small desk in {{ params.city }} that runs creator campaigns for brands. I found this address through {{ creator.found_through }}, which is why I am writing to you here and nowhere else.

{{ campaign.brand_name }} is planning a campaign for {{ campaign.product }}, with posts going live from {{ date(campaign.starts_on) }} to {{ date(campaign.ends_on) }}, and would like to work with you. This is paid work. What we would ask: {{ fields.offer_note }}. Please tell me what you charge for this, or wait for the written terms, where I will put the fee, the part paid before you post and the part paid after, for you to agree to or change.

Every paid post would need a clear ad label in the post itself, and fee, usage rights, dates and that label would be put in writing for you to agree to before you do any work. Nothing starts until you have said yes to those words.

If you are interested, reply and I will send the written terms. If not, a reply of "no" is all it takes, and I will not write to you again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us at all, reply "stop".
