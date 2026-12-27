---
id: parcel-in-transit
title: Carrier has the parcel
channel: email
audience: client_customer
purpose: Answer a routine shipping enquiry after a current carrier scan and order match.
subject: An update on your parcel
approval: always
variables: [brand]
---
Hello,

I checked the shipment you asked about. The carrier has the parcel and it is on its way. If you still need help following the shipment, reply here and we can check the latest scan.

Thank you,
{{ brand.brand_name }} support
