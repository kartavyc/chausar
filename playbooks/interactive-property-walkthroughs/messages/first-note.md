---
id: first-note
title: Our one note to an introduced client
channel: email
audience: prospect
purpose: The first and only unasked note to a broker, about one home they sell, naming who introduced us or where we saw it. Says what a walkthrough is and is not.
subject: "A room-by-room walk through {{ fields.configuration? }} in {{ fields.locality }}"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

{{#if client.introduced_by}}{{ client.introduced_by }} mentioned that you are selling {{ fields.configuration? }} in {{ fields.locality }}, {{ fields.city }}, and that buyers ask to see more before they come out for a visit.{{else}}We saw {{ fields.configuration? }} in {{ fields.locality }}, {{ fields.city }} on {{ client.found_through }}. It is a fair way from the centre, and a buyer can only see it from a few photos before deciding whether the trip is worth it.{{/if}}

We make walkthroughs from the photos you take on your own phone: a buyer starts at the door and taps their way from room to room in the order you walk it, with the floor plan beside them and your registration on every page. You get the pages as a folder to put on your site or link from a listing, and they work even without a connection.

To be plain about it: these are flat photos joined room to room. You cannot turn around inside a room as in a 360 tour, and we do not make 3D models.

If you would like to know the price for this home, just reply. If you would rather we did not write at all, reply "stop" and we will not write again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
