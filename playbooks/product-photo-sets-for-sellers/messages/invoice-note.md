---
id: invoice-note
title: Internal photo set invoice draft review
channel: in_app
audience: owner
purpose: Check the draft against the agreed fee and private photo delivery receipt.
subject: Draft photo set fee for {{ fields.sku }}
approval: never
variables: [fields]
---
Review the Money draft against order {{ fields.order_ref }} for {{ fields.sku }} and package revision {{ fields.progress.basis.revision }}. The recorded private transfer reference is {{ fields.progress.delivery.reference }}. Confirm the billed party, agreed amount and tax treatment before issuing. Include separate work only when the seller expressly accepted it.
