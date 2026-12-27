---
id: reply-plain
title: "A plain thanks that confirms nothing"
channel: email
audience: client
purpose: "The reply put in front of the owner when a review names a health or private matter, when a written draft failed a check or when two drafts were the same. It names nothing from the review, thanks the reviewer and asks them to contact the business directly."
subject: "Plain reply to {{ fields.reviewer }}"
approval: always
variables: [fields, business]
---
Dear {{ fields.reviewer }}, thank you for taking the time to write about {{ business.name }}. We take every review seriously, and we would like to hear more from you. Please contact us directly through the details on our profile so that we can listen properly.
