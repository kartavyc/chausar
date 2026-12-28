---
id: listing-packet
title: Listing change for host review
channel: document
audience: client
purpose: Show the exact title, photo and amenity text the host can verify and apply in the portal.
subject: "Proposed listing change for {{ property.property_name }}"
approval: always
variables: [fields, property, claim, proof_ref]
---
# Listing change for {{ property.property_name }}

| Item | Proposed change |
| --- | --- |
| Target listing | {{ fields.listing_id }} |
| Existing title | {{ fields.before_title }} |
| Guest-view capture | {{ fields.before_ref }} |
| New title | {{ fields.proposed_title }} |
| Cover photo | {{ fields.hero_ref }} |
| Cover caption | {{ fields.hero_caption }} |
| Amenity wording | {{ claim }} |
| Evidence reference | {{ proof_ref }} |

Check that the cover shows this property and that the caption describes what guests can actually see. Review the title and amenity claim in your platform's editor. After you apply the approved changes, open the customer view, capture it and compare the title, photo, caption and wording before handing back the result.
