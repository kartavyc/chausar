---
id: first-reply
title: First reply about a listing
channel: email
audience: prospect
purpose: Respond once to an inquiry or authorized introduction.
subject: "One Google listing for {{ fields.location_label }}"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.channel_origin == 'referral'}}The person who introduced us said you agreed to one note about the Google listing for {{ fields.location_label }}.{{else}}Thank you for asking us about the Google listing for {{ fields.location_label }}.{{/if}}

Please reply with the Google Maps link customers use and one detail you think is wrong. If there is more than one listing, please send both links and say whether customers can visit more than one staffed location. That will help us see whether the work is a correction, a move or a question about a second branch.

We can review the evidence with you before anyone decides to change a listing. Keep passwords and verification codes in your own account.

{{ params.desk_name }}

Reply stop if you would prefer no more messages.
