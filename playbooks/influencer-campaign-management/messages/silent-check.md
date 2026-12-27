---
id: silent-check
title: "A kind check that all is well"
channel: email
audience: prospect
purpose: "A gentle note to a creator who has stopped answering with work owed. No threat and no deadline beyond the dates already agreed; it asks whether they can still do it."
subject: "Are you still able to do {{ campaign.name }}?"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

We have not heard from you about {{ campaign.name }} for a while, and we know life gets busy. We would like to know whether you are still able to make the posts you agreed to.

If you can, just reply and tell us when. If you cannot, please say so; nobody is upset and we would rather know. We will sort out what has been paid so far with you in a plain, fair way.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
