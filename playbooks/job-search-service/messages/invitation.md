---
id: invitation
title: Invitation to somebody on the waiting list
channel: email
audience: client
purpose: Sent when you choose a person from the waiting list. It holds the exact notice they agree to; their yes is kept with these words.
subject: "A place has opened for you at {{ params.business_name }}"
approval: always
variables: [fields, params, notice]
---
Hello {{ fields.name }},

You filled in our form because you are thinking of changing jobs. We have room for you now.

Before we begin we need your clear agreement to this:

{{ notice }}

If that is all right with you, please answer with the one word "yes". If it is not, or you have already found something, tell us and we will leave you in peace.

What comes next is five questions. Nothing is written or sent about you until you have seen a profile made from your answers and said that it is right.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us at all, reply "stop".
