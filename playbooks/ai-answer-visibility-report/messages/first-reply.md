---
id: first-reply
title: Reply to a visibility inquiry
channel: email
audience: prospect
purpose: Acknowledge a request or permissioned introduction about the private audit.
subject: "Your AI answer visibility inquiry"
approval: always
variables: [fields, params]
---
Hello,

{{#if fields.via == 'referral'}}We received an introduction with your permission to write about {{ fields.business_name }}.{{else}}Thank you for asking about AI answer visibility for {{ fields.business_name }}.{{/if}}

We can help you check whether a set of buyer questions surfaces your business, which other businesses are named, and which links the answers show. We agree on the questions and settings, you supply the captures, and we return a private report with the evidence behind each result.

If you'd like to discuss a first wave, please send one question a buyer would ask and the city or area they have in mind. A link to your public site or listing will help us distinguish you from similarly named businesses.

Regards,
{{ params.desk_name }}

If you would prefer no further email, reply “stop”.
