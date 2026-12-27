---
id: we-cannot
title: "What we cannot do, and what we can"
channel: email
audience: prospect
purpose: "The written refusal to a business that asked for a reward for reviews, only happy customers to be asked, reviews to be written, or an honest review to be pushed off. It says which rule it is and offers what the desk does do."
subject: "About what you asked for at {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for your reply. You asked for this, as we read your reply:

{{ fields.forbidden_what? }}

We cannot do that, and I would rather say why than leave it unanswered.

Google's own policy for reviews does not let a business give a reward for a review, choose to ask only the customers likely to be positive, discourage negative ones, or have reviews written for it. Reviews are meant to describe a real experience. We keep to those rules for every business we work with, so we would be unable to do this for you at any price.

What we can do is ask every customer who really visited and agreed to be contacted, the same way, for an honest review, and draft a reply to every review you receive, harsh ones too, for you to post yourself. If that is useful to you, reply and say so and we will start from there.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
