---
id: invoice-review
title: Private centre invoice review
channel: in_app
audience: owner
purpose: Check the original handoff and the centre's agreed fee before the owner issues the draft.
subject: "Check centre charge for {{ fields.period }}"
approval: never
variables: [fields, params]
---
Open the draft in Money and match the paying centre to the signed pilot. The agreed service component is {{ params.report_fee }} per original report. Confirm the accountant’s tax treatment and the payment term of {{ params.terms_days }} days from issue. Review the recorded handoff before issuing. Use the invoice’s document number, date and due date when you share the issued document privately with the adult buyer. Leave learner information and guardian details out of the invoice correspondence.
