---
id: draft-for-review
title: "A draft for the brand to review"
channel: email
audience: client
purpose: "One creator's draft sent to the brand with the caption, a link to the draft and the result of our check for the ad label. Asks for an approval or for specific changes, and says which round it is."
subject: "Draft for your review: {{ fields.label }}, round {{ round }}"
approval: always
variables: [fields, params, campaign, round, label_check]
---
Hello {{ campaign.brand_name }} team,

Here is the draft for {{ fields.label }}, to go live on {{ date(fields.due_on) }}.

Caption:
{{ fields.caption }}

Draft: {{ fields.draft_link? }}

Our check for the ad label {{ campaign.disclosure_label }} in the caption: {{ label_check }}. A person will look again on the live post.

Please reply "approved", or tell us exactly what to change. This is round {{ round }} of the {{ campaign.rounds_included }} included in your agreement.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
