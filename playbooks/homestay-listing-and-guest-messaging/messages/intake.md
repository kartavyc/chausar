---
id: intake
title: Homestay pilot intake
channel: document
audience: client
purpose: Collect what the desk needs for one property's agreed pilot.
subject: "Plan for {{ fields.property_name }}"
approval: always
variables: [fields, params]
---
# Pilot plan for {{ fields.property_name }}

Please send the platform listing identifier, a dated screenshot of the guest view, the photo you would like to use as the cover and the property record that supports one amenity claim. If the facility is limited to one room or has conditions, flag those before we draft.

Name the person who can check the booking ledger and a second calendar for the same room and dates. Give us the duty host and backup, the hours someone will review replies and the channel guests already use. Use your own listing account for edits and keep guest conversations in their original channel. For a mailbox you authorize us to use, we'll confirm it belongs to this property before preparing email.

The pilot fee is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will write down the listing, review hours, number of inbox cases and handoff date before work begins.

Keep guest IDs, door access details and payment information in your own systems. The desk only needs evidence references and the minimum facts needed for a reply.
