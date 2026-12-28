---
id: client-report
title: Monthly marketing report
channel: document
audience: client_customer
purpose: Present the agency's approved account-level observations and next actions.
subject: "{{ draft.month }} marketing report"
approval: always
variables: [draft]
---
# {{ draft.client }} | {{ draft.month }}

Prepared by {{ draft.agency }} · Revision {{ draft.revision }}{{ draft.replacement? }}

Period {{ draft.start }} to {{ draft.end }} inclusive ({{ draft.timezone }}).

## Results

{{ draft.results }}

## What to take from these numbers

{{ draft.insights }}

Each KPI uses its named source. Channel and CRM measures can describe the same activity, so we keep them separate. Month-to-month changes use full calendar months, which can have different numbers of days. The observations describe what moved and do not attribute the change to a campaign.

## Work completed and next steps

- {{ draft.completed }}
- {{ draft.followup }}
- {{ draft.next }}

Please raise questions with your agency account team. If a later source export changes a figure, the account team can issue a numbered replacement.
