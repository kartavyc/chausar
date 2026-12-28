---
id: weekly-report
title: Weekly report to a practice
channel: email
audience: client
purpose: Appointments held, cancelled and missed since the last report, and the no-show rate against the practice's own baseline.
subject: "Your appointments: report to {{ date(today) }}"
approval: always
variables: [fields, params, metrics, report, today]
---
Hello {{ fields.contact_name? }},

{{#if report.first}}This first report covers appointments we tracked from the start of your reminder service through {{ date(report.to) }}.{{else}}Here are the appointment outcomes recorded since your {{ date(report.last_on) }} report, through {{ date(report.to) }}.{{/if}}

- Appointments that took place: {{ coalesce(metrics.appointments_held, 0) }}
- Cancelled in advance: {{ coalesce(metrics.cancellations, 0) }}
- Missed without notice: {{ coalesce(metrics.no_shows, 0) }}

{{#if coalesce(metrics.appointments_held, 0) + coalesce(metrics.no_shows, 0) > 0}}Your no-show rate in this time was {{ metrics.no_show_rate }} percent. Before we started you estimated it at {{ fields.baseline_no_show_pct }} percent.{{else}}No appointments were recorded as held or missed in this time, so there is no rate to show.{{/if}}

If an appointment is shown wrongly, tell us and we will correct it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
