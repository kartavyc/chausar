---
id: billing-review
title: Review the accepted clip pack before issuing its invoice
channel: in_app
audience: owner
purpose: Reconcile the fee against the producer's written decision.
approval: never
variables: [fields, params]
---
Open the Money draft for {{ fields.recording }}, edition {{ fields.edition }}. Confirm the producer's written acceptance and private delivery reference are in the batch, and that the draft matches the agreed {{ money(params.batch_fee) }} pack fee. If the producer agreed another amount for a different scope, resolve the draft before issuing it. Use the issued invoice from Money for any client correspondence.
