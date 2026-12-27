---
id: month-report
title: "The month's report"
channel: email
audience: client
purpose: "One letter on the first of the month, covering everything recorded since the last one: visits listed, requests sent, customers not asked with each reason, reviews received by stars and where each reply stands. Lines add up, and what is not explained is said."
subject: "{{ fields.name }}: your reviews and requests, to {{ date(report.to) }}"
approval: always
variables: [fields, params, metrics, report, listed, today]
---
Hello {{ fields.contact_name? }},

{{#if report.first}}This is your first report. It covers everything we recorded since you started with us, up to {{ date(report.to) }}.{{else}}This report covers everything recorded from your last report on {{ date(report.last_on) }} up to {{ date(report.to) }}.{{/if}}

Customers

Visits on the lists you sent us: {{ coalesce(metrics.visits_listed, 0) }}
- Requests that were sent: {{ coalesce(metrics.requests_sent, 0) }}
- Not asked: {{ coalesce(metrics.held_back, 0) }}, which is
  - no agreement to be contacted on the list: {{ coalesce(metrics.held_no_agreement, 0) }}
  - staff, family or a friend of staff: {{ coalesce(metrics.held_related, 0) }}
  - no bill or booking number, or no day: {{ coalesce(metrics.held_no_proof, 0) }}
  - visit longer ago than {{ params.ask_within_days }} days: {{ coalesce(metrics.held_too_old, 0) }}
  - no email: {{ coalesce(metrics.held_no_contact, 0) }}
  - already asked, or asked us to stop: {{ coalesce(metrics.held_asked_before, 0) }}
- Not yet sent, waiting for a day or for the request to be approved, or held back before it left: {{ coalesce(metrics.visits_listed, 0) - coalesce(metrics.requests_sent, 0) - coalesce(metrics.held_back, 0) }}
{{#if coalesce(metrics.held_back, 0) - coalesce(metrics.held_no_agreement, 0) - coalesce(metrics.held_related, 0) - coalesce(metrics.held_no_proof, 0) - coalesce(metrics.held_too_old, 0) - coalesce(metrics.held_no_contact, 0) - coalesce(metrics.held_asked_before, 0) != 0}}- Not asked and not explained by a reason above: {{ coalesce(metrics.held_back, 0) - coalesce(metrics.held_no_agreement, 0) - coalesce(metrics.held_related, 0) - coalesce(metrics.held_no_proof, 0) - coalesce(metrics.held_too_old, 0) - coalesce(metrics.held_no_contact, 0) - coalesce(metrics.held_asked_before, 0) }}
{{/if}}
Every customer who could be asked got the same request. We never choose by how a customer seemed to feel, and we never offer anything for a review.

Reviews you sent us

Received: {{ coalesce(metrics.reviews_in, 0) }}
- Five stars: {{ coalesce(metrics.stars_5, 0) }}
- Four stars: {{ coalesce(metrics.stars_4, 0) }}
- Three stars: {{ coalesce(metrics.stars_3, 0) }}
- Two stars: {{ coalesce(metrics.stars_2, 0) }}
- One star: {{ coalesce(metrics.stars_1, 0) }}
{{#if coalesce(metrics.reviews_in, 0) > 0}}Average: {{ metrics.stars_average }} stars, for these reviews only. It is not the rating your whole profile shows.{{else}}No review was sent to us in this time, so there is no average.{{/if}}

Where the replies stand, for these reviews
- Posted by you: {{ coalesce(metrics.replies_posted, 0) }}
- A draft or plain thanks is waiting for you: {{ coalesce(metrics.replies_waiting, 0) }}
- You chose no reply, or it was a repeat: {{ coalesce(metrics.replies_left, 0) }}
- Not yet drafted: {{ coalesce(metrics.reviews_in, 0) - coalesce(metrics.replies_posted, 0) - coalesce(metrics.replies_waiting, 0) - coalesce(metrics.replies_left, 0) }}

{{#if len(listed.replies_waiting) > 0}}Waiting for you
{{#each listed.replies_waiting}}- {{ item.fields.reviewer }}, {{ item.fields.stars }} {{#if item.fields.stars == 1}}star{{else}}stars{{/if}}, written {{ date(item.fields.reviewed_on) }}
{{/each}}
{{/if}}A review is counted in the letter of the period when we recorded it, and shown as it stands today. We count only the reviews and visit lists you sent us, and we cannot promise a number of reviews or stars.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
