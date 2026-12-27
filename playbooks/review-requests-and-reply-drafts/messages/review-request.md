---
id: review-request
title: "Request for an honest review"
channel: email
audience: client_customer
purpose: "One plain request to a real customer who agreed to be contacted, from the business's own mailbox, the same words for everyone, asking for an honest review of any kind and saying how to stop."
subject: "How was your visit to {{ business.name }}?"
approval: always
variables: [fields, business]
---
Hello {{ fields.name }},

Thank you for visiting {{ business.name }} on {{ date(fields.visit_on) }}. We would like to know what you honestly thought of it, good or bad. A review helps other people decide, and it shows us what to do better.

You can write one here: {{ business.review_link }}

It is entirely up to you, and what you write is yours. This is the only time we will ask. If you would rather we did not write to you again, reply "stop" and we will not.

Thank you,
{{ business.name }}
