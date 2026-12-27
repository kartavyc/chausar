---
id: first-reply
title: Reply to a restaurant's inquiry
channel: email
audience: prospect
purpose: Answer a request for one reply from the desk.
subject: "Delivery menu review for {{ fields.restaurant }}"
approval: always
variables: [fields, introduction, params]
---
Hello {{ fields.contact }},

I'm writing from {{ params.desk_name }} about the delivery menu review you asked us to discuss through {{ introduction.referral_note }}.

For a first look, tell us which kitchen and delivery storefront you want to check and name a dish whose online listing has been hard to keep current. If the same brand runs from more than one kitchen, tell us which one fulfils orders for that storefront.

We compare the storefront with the menu your manager authorizes for that kitchen. You'll see the proposed values before approving a change, and your portal editor can check the customer view after applying it. Please keep login details and customer orders out of your reply.

If you'd prefer to leave it there, reply stop.

{{ params.desk_name }}
