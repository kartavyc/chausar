---
id: invoice-note
title: Cover note for the homestay pilot invoice
channel: document
audience: client
purpose: Identify the accepted pilot on the separate document after the host verifies the handoff.
subject: "Pilot invoice for {{ property.property_name }}"
approval: always
variables: [fields, property]
---
The agreed pilot covered listing {{ fields.listing_id }} and the guest queue for {{ property.property_name }}. We recorded the customer-view evidence under {{ fields.after_ref }} and the agreed handoff under {{ fields.handoff_ref }}.

Please use the invoice number, total and due date on the issued invoice. If a line on it needs checking, refer to the pilot scope when you write to us.
