---
id: handover
title: Private callback pilot handover
channel: document
audience: client
purpose: Give the client an attributable reconciliation for the agreed export and show unresolved exceptions.
subject: "Callback handover for {{ fields.label }}"
approval: always
variables: [fields, summary, coverage, from_date, through_date, median, rows, snapshot]
---
# Callback pilot handover

- Pilot: {{ fields.label }}
- Provider export dates: {{ from_date }} through {{ through_date }} inclusive
- Coverage checked against: {{ coverage }}
- Register snapshot: {{ snapshot }}

## Missed events and dispositions

We compared {{ summary.missed }} distinct missed event IDs against the agreed export. {{ summary.repeated }} additional register rows were repeated appearances of those IDs. Each missed event appears in one of the following groups.

| Current disposition | Events |
| --- | ---: |
| Provider-confirmed callback | {{ summary.attempts }} |
| Provider log checked, no attempt | {{ summary.no_attempt }} |
| Released, awaiting reconciliation | {{ summary.released }} |
| Provider result uncertain | {{ summary.uncertain }} |
| Awaiting evidence or owner review | {{ summary.held }} |
| Excluded by the owner | {{ summary.excluded }} |

Median elapsed time from the missed event to the confirmed attempt: {{ median }}. This uses every provider-confirmed attempt in the table, including no-answer attempts.

## Connections and enquiry outcomes

| Measure | Events |
| --- | ---: |
| Connected to the intended caller | {{ summary.reached }} |
| Quote on record | {{ summary.quote }} |
| Booking on record | {{ summary.booking }} |

Quote and booking figures are included in the connection count. The table uses the latest recorded disposition for each case, so an enquiry that progressed from a quote to a booking appears in the booking row.

Confirmed attempts with a window or suppression incident: {{ summary.breach }}. Check any such attempt against the case history and agreed escalation procedure.

## Case reconciliation

| Case | Provider missed date | Latest disposition | Outbound receipt |
| --- | --- | --- | --- |
{{ rows }}

Please compare the counts to your provider export and check any unresolved cases with your operator. For an uncertain result, ask for the original provider evidence and keep the release blocked. Once the coverage and case register agree, confirm acceptance of this exact handover revision through the agreed private route.
