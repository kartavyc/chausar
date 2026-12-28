---
id: first-reply
title: Reply to an invited catalogue inquiry
channel: email
audience: prospect
purpose: Reply once to a seller who asked about catalogue review.
subject: "Catalogue pilot for {{ fields.seller_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

Thanks for asking {{ params.desk_name }} about reviewing your marketplace catalogue.

Which marketplace and product category would you like to start with? If there is already an upload problem, tell us the SKU and the wording the portal gave you. You can leave out account details and any customer information.

We can review a small batch against your product master and the current category template. You'll see what needs fixing and which file your nominated uploader can review. After you share the platform ticket and listing evidence, we'll show where each SKU ended up.

If you would prefer to end the conversation here, reply stop.

{{ params.desk_name }}
