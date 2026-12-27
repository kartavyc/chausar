---
id: follow-up
title: Measured pilot follow-up
channel: email
audience: client
purpose: Compare matched timing and operating counts from the owner's observation.
subject: "Enquiry flow review for {{ fields.firm }}"
approval: always
variables: [fields, pilot, review, params]
---
Hello {{ fields.firm }} team,

Here is the review of build {{ fields.accepted_build }} for {{ date(pilot.from_on) }} to {{ date(pilot.to_on) }}, from the observation log {{ pilot.log_ref }}.

- {{ pilot.submissions }} distinct eligible submissions: {{ pilot.tracked }} with one matching row and no outstanding exception, plus {{ pilot.exceptions }} that needed exception handling.
- {{ pilot.duplicate_ids }} eligible submission IDs produced an extra row or notice.{{#if pilot.duplicate_ids > 0}} These are included in the exception count.{{/if}}
- For {{ pilot.timed_count }} comparable submissions, the manual process took {{ fields.baseline_minutes }} minutes and pilot handling took {{ pilot.pilot_minutes }} minutes, including checks and exception work. The difference (manual minus pilot) was {{ review.minutes_saved }} minutes. The target was {{ fields.target_minutes }} handling minutes or less for this sample.

{{#if pilot.duplicate_ids > 0}}Extra effects were recorded. Please keep the manual route available, pause the affected automation and reconcile the listed source IDs before considering any expansion.{{else}}{{#if pilot.exceptions > 0}}Please review the exception entries and their causes before expanding the route.{{else}}Review the access list and run log at your next desk check. Repeat the sandbox suite before changing the form fields or connection.{{/if}}{{/if}}

{{ params.service_name }}
