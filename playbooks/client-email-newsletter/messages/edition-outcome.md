---
id: edition-outcome
title: Newsletter outcome note
channel: email
audience: client
purpose: Explain the actual campaign outcomes and the next editorial experiment.
subject: "Results for {{ fields.label }}"
approval: always
variables: [fields, programme, result, params]
---
Hello {{ programme.contact_name }},

Here is the outcome for {{ fields.label }}, using the two reports from your email platform for campaign {{ result.campaign }}. The approved audience had {{ result.approved }} readers. The send receipt shows {{ result.attempted }} attempted, and the final delivery figures account for those attempts as shown below.

{{#if result.incident}}The send receipt and approved audience did not reconcile. The next release is on hold while we trace that difference in your account.

{{/if}}After 48 hours ({{ result.early.on }})

- Delivered {{ result.early.delivered }}, bounced {{ result.early.bounced }}, pending or otherwise unresolved {{ result.early.unresolved }}.
- Reported unique opens {{ result.early.opens }}. Unique clickers on the main link {{ result.early.clicks }}.
- Unsubscribes {{ result.early.unsubscribes }}. Complaints {{ result.early.complaints }}.

After seven days ({{ result.final.on }})

- Delivered {{ result.final.delivered }}, bounced {{ result.final.bounced }}, pending or otherwise unresolved {{ result.final.unresolved }}.
- Reported unique opens {{ result.final.opens }}. Unique clickers on the main link {{ result.final.clicks }}.
- Unsubscribes {{ result.final.unsubscribes }}. Complaints {{ result.final.complaints }}.

{{ result.rates }} Opens can include privacy-related activity. A click does not tell us whether someone booked or bought.

{{#if result.pause}}Please check that the email platform has applied the opt-outs and complaint exclusions, investigate the affected segment, and keep the next edition on hold until we have reviewed the cause together.{{else}}For the next issue, I'd try this.

{{ result.next_step }}{{/if}}

{{ params.owner_name }}
{{ params.desk_name }}
