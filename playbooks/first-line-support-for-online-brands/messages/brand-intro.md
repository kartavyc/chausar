---
id: brand-intro
title: Offer a support queue pilot
channel: email
audience: prospect
purpose: Write once to a brand with a confirmed business enquiries address and a public support signal.
subject: Email support for {{ fields.brand_name }}
approval: always
variables: [fields, params]
---
Hello,

I came across {{ fields.signal }} on {{ fields.brand_name }}’s public pages.

I run {{ params.desk_name }}. We cover first-line email for online stores, starting with routine shipping and return enquiries. The brand keeps decisions about refunds, disputes and safety. The weekly ledger shows what was answered, what is waiting and which targets were missed.

If you are considering extra coverage, reply with the channels you need staffed and a rough ticket count. Please leave customer details out of this first note.

If you would rather hear nothing further from us, reply “stop”.
