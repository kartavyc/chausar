---
id: profile-packet
title: Candidate review copy of the profile and role worksheet
channel: document
audience: client_customer
purpose: Review source-derived facts and the exact recipient scope before the agency handover.
subject: "Candidate review | {{ packet.role }}"
approval: always
variables: [packet]
---
# Candidate review | {{ packet.role }}

Case {{ packet.case_key }}

Recipient route {{ packet.recipient }}

Edition {{ packet.edition }} / revision {{ packet.version }}

Your agency will identify the named recipient and private route during this review. Please check the facts and tell the custodian if any are wrong or if the recipient or route differs from what you agreed. You can ask the custodian to stop the handover or withdraw permission.

## Formatted profile

{{ packet.profile }}

## Role evidence worksheet

{{ packet.worksheet }}

The recruiter reviews the evidence and any open questions. Hiring decisions are made by people.
