---
id: guardian-report
title: Private family report for educator review
channel: document
audience: owner
purpose: Review the exact family-facing copy before a private handoff by the centre.
subject: "{{ draft.subject }} progress report | {{ draft.month_label }}"
approval: always
variables: [draft]
---
# {{ draft.name }}’s {{ draft.subject }} progress report

{{ draft.centre }} · {{ draft.month_label }} · Edition {{ draft.edition }}{{ draft.replacement? }}

## Lessons this month

{{ draft.attendance }}

## What your tutor saw

{{ draft.observation }}

## Assessment evidence

{{ draft.assessment }}

## What to practise next

{{ draft.practice }}

Please bring questions to your tutor through the centre’s usual private contact route.
