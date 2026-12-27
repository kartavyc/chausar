---
id: price-for-one-home
title: The price for one home
channel: email
audience: prospect
purpose: What a walkthrough of this one home costs, in two halves, what the client does and what they get, before they agree.
subject: "A walkthrough of {{ fields.ref }}: what it costs"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

Here is how a walkthrough of {{ fields.configuration? }} in {{ fields.locality }} would go.

1. You answer a few questions: your phone and office for the pages, your RERA registration and the project's, who took the photos, and whether anyone lives in the home.
2. You walk the home with your phone and take one photo of each room from the doorway, then fill in a short room sheet we send you with an example.
3. We join the photos room to room, put the floor plan beside them, check every page, and send you the result to look at.
4. One round of changes is included: a room photographed again, a way between rooms moved, a name changed.
5. When you say it is right, the pages are yours to keep and to put wherever you like.

The price for this home is {{ money(params.first_half) }} when you say yes and {{ money(params.second_half) }} when you tell us the walkthrough is right.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to both.{{/if}} Each half is invoiced at the start of the following month.

It is made of your flat photos, so it is not a 3D or 360 tour. Reply "yes" to go ahead.

To hear nothing more from us, reply "stop" and we will not write again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
