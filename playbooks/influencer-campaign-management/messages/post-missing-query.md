---
id: post-missing-query
title: "A post cannot be found"
channel: email
audience: prospect
purpose: "Asks the creator what happened to a live post that a person could not find, with no blame, and asks whether they can put it back."
subject: "{{ fields.label }}: we cannot see it any more"
approval: always
variables: [fields, params, campaign, creator]
---
Hello {{ creator.name? }},

When a person here looked at {{ fields.label }} on {{ date(fields.missing_on) }}, we could not find it any more. It may have gone by mistake, been taken down by the platform or been taken down by you for a reason of your own.

Could you tell us what happened? If it can be put back with the ad label {{ campaign.disclosure_label }}, please do and send us the new link. If you took it down on purpose, please tell us why. The balance is held until we have talked, as the terms say, and nothing else is decided before then.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
