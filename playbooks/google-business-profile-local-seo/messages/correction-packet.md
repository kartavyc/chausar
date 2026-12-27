---
id: correction-packet
title: Approved correction for the Google account holder
channel: document
audience: client
purpose: Provide the exact single-field packet, evidence references and manual verification steps.
subject: "Correction to review for {{ location.location_label }}"
approval: always
variables: [location, fields, packet, params]
---
Hello,

Please check the current field on the profile you control for {{ location.location_label }} ({{ packet.place }}). Here is the correction we reviewed together.

- Field: {{ packet.field_label }}
- Public value when checked: {{ packet.before }}
- Proposed value: {{ packet.after }}
- Evidence references: {{ packet.before_ref }} and {{ packet.corroboration_ref }}

If the listing or the current value has changed since that check, pause and tell us what you see. Use your own Google account to submit the exact agreed value. For an address correction, first resolve any move or duplicate in your account with Google and have us check the canonical listing again.

Let us know the date and Google status after submission. When the new value is public, record a fresh capture with its date so we can check the change. Leave any further sensitive correction on hold while the first one is pending.

{{ params.desk_name }}
