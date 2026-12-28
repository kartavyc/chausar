---
id: cutoff-note
title: Claim or appeal cutoff reminder
channel: email
audience: client
purpose: Bring a sourced deadline to the attention of the one approved seller contact.
subject: "Recorded {{ action }} cutoff for {{ fields.label }}"
approval: always
variables: [fields, params, cutoff, action]
---
Hello,

The recorded cutoff for {{ action }} on {{ fields.label }} is {{ cutoff }}.

Please compare it with the seller portal before acting. If your operator has already submitted, give us the portal receipt and its timestamp. If the cutoff changed or the evidence is incomplete, tell us what the portal shows so we can update the case.

{{ params.desk_name }}
