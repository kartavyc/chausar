---
id: cancellation
title: A client cancelled
channel: email
audience: client
purpose: Tells the practice the same day that a client cancelled, so the slot can be offered to someone else.
subject: "{{ appointment.client_name }} cancelled {{ datetime(appointment.starts_at) }}"
approval: always
variables: [fields, params, appointment]
---
Hello {{ fields.contact_name? }},

{{ appointment.client_name }} answered our reminder and cannot come on {{ datetime(appointment.starts_at) }}. We have marked it cancelled on our copy of your diary. The time is free to offer to someone else.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
