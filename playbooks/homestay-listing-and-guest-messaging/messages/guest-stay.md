---
id: guest-stay
title: Reply about a verified reservation
channel: email
audience: client_customer
purpose: Answer a guest whose original address and confirmed stay were checked against the host's booking ledger.
subject: The dates on your reservation
approval: always
variables: [arrival, departure]
---
Hello,

I’ve checked your reservation. The arrival date on the booking is {{ arrival }}, and the departure date is {{ departure }}.

If you need different dates, please request the change through the channel where you booked so the host can check the new dates and respond there.

The host
