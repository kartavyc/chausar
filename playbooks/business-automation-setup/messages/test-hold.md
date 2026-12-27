---
id: test-hold
title: Sandbox hold notice
channel: document
audience: client
purpose: Explain a held review and the next safe step.
subject: "Sandbox review held for {{ fields.firm }}"
approval: always
variables: [fields]
---
The enquiry flow for {{ fields.firm }} is on hold. Keep the manual intake process running.

{{ fields.review_note }}

The next review needs a fresh sandbox record for the build under review. If there was an ambiguous write, compare the form submission ID with the tracker before re-entering it. Check the internal mailbox as well before you re-send a notice. Ask the account owner to pause the route if a real destination could have been affected.
