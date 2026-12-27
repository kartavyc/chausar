---
id: payment-sheet
title: "Payments to make"
channel: in_app
audience: owner
purpose: "For the owner only. Lists each creator payment that is due, with the agreement, the kind of payment and why it is due, so the owner can pay from the bank and record each one. It is never sent to a creator or a brand."
subject: "Creator payments due on {{ date(today) }}"
approval: never
variables: [params, payments, today]
---
These creator payments are due. Pay each one from your bank, then record it with its bank reference. Chausar does not pay, and it holds no bank details: read each creator's payment details in their own reply.

{{#each payments}}- {{ item.fields.name }}: {{ money(item.fields.amount) }}, the {{ item.fields.kind }} part.
{{/each}}
Held payments are not on this list. Each shows why it is held on the agreement.
