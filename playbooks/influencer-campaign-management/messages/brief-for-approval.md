---
id: brief-for-approval
title: "The brief, for the brand's approval"
channel: email
audience: client
purpose: "The brief exactly as creators will read it, sent to the brand to approve before any creator is asked."
subject: "Your brief for approval: {{ fields.name }}"
approval: always
variables: [fields, params, brand]
---
Hello {{ brand.contact_name? }},

This is the brief exactly as creators will read it. Please reply "approved" if it is right, or tell us what to change.

Campaign: {{ fields.name }}
Brand name creators will see: {{ fields.brand_name }}
What is promoted: {{ fields.product }}
Posts go live from {{ date(fields.starts_on) }} to {{ date(fields.ends_on) }}.

What the post should show and say:
{{ fields.brief }}

What creators may say:
{{ fields.claims_ok }}

What creators must not say:
{{ fields.claims_not_ok }}

Hashtags: {{ fields.hashtags? }}
Promo code: {{ fields.promo_code? }}
Link: {{ fields.link? }}
Ad label every post must carry: {{ fields.disclosure_label }}

Rounds of changes on each draft: {{ fields.rounds_included }}. A further round needs your yes and the creator's.

Creators will not see your budget or your contact details. They will see the brand name, this brief and their own terms.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
