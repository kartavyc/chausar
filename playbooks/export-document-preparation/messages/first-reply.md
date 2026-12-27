---
id: first-reply
title: Reply to a requested introduction
channel: email
audience: prospect
purpose: Confirm what the exporter wants checked after their introduction.
subject: A paperwork check for your next shipment
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

You asked about export paperwork through {{ fields.introduction_from }}. If there is a shipment in view, please tell me which purchase order it is, the destination and who will review the papers at your forwarder. Please leave attachments and bank details out of this first reply.

I can explain how we compare your order, invoice draft and carton tally before your forwarder reviews the pack.

If the shipment has already moved or you'd prefer no further email, reply stop.

{{ params.desk_name }}
