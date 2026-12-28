---
id: first-reply
title: First reply about agency reporting
channel: email
audience: prospect
purpose: Acknowledge an inquiry or an introduction that gave permission for one reply.
subject: A sample monthly report for your agency
approval: always
variables: [fields, params]
---
Hello {{ fields.client_name }} team,

{{#if fields.via == 'referral'}}Thank you for agreeing to an introduction.{{else}}Thank you for asking about monthly client reports.{{/if}}

We turn aggregate exports into a monthly draft under your agency's name. When a source arrives late or its definition changes, the report names the gap so your account team can explain it. Your reviewer checks the wording and handles client delivery.

If a trial would help, reply with the sources you report from, your deadline and who reviews the draft. Please keep exports and access details out of this first reply.

{{ params.desk_name }}

Reply "stop" if you prefer no further notes.
