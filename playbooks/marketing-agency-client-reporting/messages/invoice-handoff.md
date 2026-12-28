---
id: invoice-handoff
title: Agency billing review
channel: in_app
audience: owner
purpose: Remind the owner which handoff qualifies for the original monthly fee.
subject: Check the fee for {{ fields.month }}
approval: never
variables: [fields]
---
Compare the Money draft against the accepted agency quote and the handoff reference on this record. Check the paying agency, amount, tax and terms before issuing through Money. Corrections to this same client-month carry no additional fee.
