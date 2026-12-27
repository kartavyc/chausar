---
id: intake-and-photos
title: Questions and how to take the photos
channel: email
audience: client
purpose: Sent after the client's yes. Asks the questions the pages and the photo rights depend on, and explains how to take the photos and fill in the room sheet.
subject: "{{ fields.ref }}: a few answers, then your photos"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name? }},

Thank you for going ahead. Please answer these first:

1. The phone and WhatsApp number the pages should show, with the country code.
2. Your office, as a buyer would find it: the road and the area. Never a home address.
3. Your RERA agent registration and the authority's name, as the register shows them, and the project's registration if the home is under construction or newly launched.
4. Does anyone live in the home now? If so, have they agreed in writing to photos of their rooms being put online?
5. Did you take the photos yourself, or do you hold them in writing from whoever did? And can no face, name plate, family picture or document be made out in any of them?
6. The address for our invoices, the state your office is in, and your GSTIN if you have one.

Taking the photos: hold the phone sideways at chest height, stand in the doorway, switch the lights on, and make sure nobody is in the room. One photo per room, in the order you would show it to a buyer, and the floor plan if you have one.

The room sheet has one row per photo, with the columns Order, Room, Shows, Name, Photo, Ways, On plan. For example:

1, hall, living_room, Hall, hall.jpg, kitchen@80 50; bed1@20 45, 40 55

That row says: the first stop is the hall, shown in hall.jpg; on that photo the way to the kitchen is 80% across and halfway down, the way to the first bedroom 20% across; on the plan the hall is 40% across and 55% down. Shows is one of entrance, living_room, kitchen, bedroom, bathroom, balcony, view, exterior, amenity, other or floor_plan.

We read your registrations on the authority's register before anything is made.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
