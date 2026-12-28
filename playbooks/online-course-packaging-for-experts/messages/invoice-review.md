---
id: invoice-review
title: Course pilot billing review
channel: in_app
audience: owner
purpose: Prompt the owner to reconcile the one draft against the accepted package.
subject: "Review the fee for {{ fields.package_name }}"
approval: never
variables: [fields]
---
Compare the signed quote and buyer details with the fee in Money. Check the expert's acceptance and the private transfer evidence for {{ fields.package_name }}, revision {{ fields.edition }}.

If the pilot has already been invoiced, keep using the same invoice record. Issue only after checking the fee, tax and due date. Share the issued invoice file with the expert through the agreed billing route.
