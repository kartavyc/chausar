---
id: kept-for-good
title: The walkthrough is yours
channel: email
audience: client
purpose: Confirms the version the client approved is theirs and says plainly what they keep and how they may use it.
subject: "{{ fields.ref }}: the walkthrough is yours"
approval: always
variables: [fields, params, version, client]
---
Hello {{ client.contact_name? }},

Thank you. Version {{ version }}, the one you looked at, is the final walkthrough of {{ fields.configuration? }} in {{ fields.locality }}.

What you keep: the zip we sent with that version, holding every page, your photos in web sizes and a note for whoever puts it online. Put it on your own site, link to it from a listing, or open it from a laptop at a visit. It needs no account with us and no connection, and it does not stop working if you stop working with us.

When the home is sold or let, take the pages down; a walkthrough of a home that is no longer for sale misleads buyers. If the price, the registration or a room changes, write to us and we will quote the change.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
