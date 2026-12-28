---
id: setup-offer
title: Storefront pilot offer
channel: document
audience: client
purpose: Present the fixed setup quote and handoff responsibilities.
subject: "A WhatsApp Business setup for {{ fields.shop_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

The fixed fee for the storefront setup is {{ money(params.setup_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We invoice after you verify the setup. Payment is due in {{ params.due_days }} days. You pay any app or provider charges directly.

We'll prepare the catalogue and reply pack and walk through the settings with you. You'll enter the settings on your device. For the pilot, we'll review one offer and compare the proposed audience with your signup and stop records. You keep your account access and release any message yourself. The pilot can stay on hold if the evidence or current app capability is unclear.
