---
id: walkthrough-refused
title: The room sheet could not be read
channel: email
audience: client
purpose: Tells a broker which rows of their walkthrough's room sheet did not fit and why. Nothing from it was used.
subject: "The walkthrough of {{ listing }}: the room sheet needs a change"
approval: always
variables: [fields, params, listing, reasons]
---
Hello {{ fields.contact_name? }},

Thank you for the photos of {{ listing }}. We could not use the room sheet with them as it is, so nothing was put in the walkthrough yet. Here is what needs a change:

{{#each reasons}}- {{ item }}
{{/each}}
Please send the corrected sheet with the same photos. The walkthrough shows only your own photos, in the order you give, and the ways between rooms that you mark.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
