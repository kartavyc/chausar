---
id: invited-intro
title: Reply to an invited enquiry
channel: email
audience: prospect
purpose: Scope a requested or invited introduction.
subject: "One enquiry flow for {{ fields.firm }}"
approval: always
variables: [fields, request, params]
---
Hello {{ fields.firm }} team,

{{#if request.origin_route == 'invited_referral'}}Thank you for agreeing to an introduction about your enquiry process.{{else}}Thank you for asking us about your enquiry process.{{/if}} We set up a single form-to-tracker flow with an email to the person on your team who takes the next step.

Could you show us where one enquiry starts, where staff record it now and what they do if the same submission arrives twice? Please use an invented example. Tell us who owns the form and sheet, who should get the internal alert, and how many enquiries you normally handle in a month.

We can use those answers to prepare a field map, a fixed fee and an estimate of the tool cost. Please leave passwords, access links and customer records out of your reply.

{{ params.service_name }}

If you would rather stop here, reply “stop”.
