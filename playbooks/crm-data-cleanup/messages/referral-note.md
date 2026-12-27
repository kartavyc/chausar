---
id: referral-note
title: Introduction for a CRM implementation partner
channel: email
audience: prospect
purpose: Offer a referral path to a business that works on CRM implementations.
subject: "A cleanup option for your CRM migrations"
approval: always
variables: [fields, params]
---
Hello {{ fields.company }} team,

I came across your CRM work through {{ fields.found_at }}. {{ fields.reason }}

At {{ params.trading_name }}, we help a sales team check one contact export before a migration or consolidation. We map which IDs share a contact key, ask the team's CRM steward to confirm the IDs they recognise, and leave uncertain records separate. A delivery pack includes counts, a cleaned CSV and an audit the steward can use to check or reverse the work.

If a client has a migration coming up and has asked about cleanup, you are welcome to introduce us. Please keep contact files in your client's approved transfer channel.

Regards,
{{ params.trading_name }}

If you would prefer no further notes, reply "stop".
