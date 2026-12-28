---
id: decline-note
title: Decline an out-of-scope release request
channel: document
audience: client
purpose: Decline work outside the functional staging service.
subject: "Your request for {{ fields.app_label }}"
approval: always
variables: [fields, params]
---
Hello,

We are unable to take this request as scoped. Our service covers agreed mobile flows in an authorized staging or sandbox environment using synthetic identities. Tester enrollment, ratings, production transactions and security assessments are outside the engagement.

If you would like an independent functional round, send the build numbers and the staging flows you want checked so we can scope it with you.

Regards,
{{ params.desk_name }}
