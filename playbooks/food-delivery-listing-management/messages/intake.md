---
id: intake
title: Information for a correction round
channel: document
audience: client
purpose: Provide the manager with the intake sheet for an agreed correction.
subject: "Before we review the menu for {{ fields.restaurant }}"
approval: always
variables: [fields, params]
---
# Before we review the menu for {{ fields.restaurant }}

Please name the kitchen, brand, platform and partner storefront ID for each round. If two stores use the same dish name, include the item or variant ID from each store so the right one is changed.

Share the current menu revision your manager authorizes for that storefront and a dated capture of the live listing. Include the amount shown to the customer, how tax is shown, any options and ingredient disclosures, and whether customers can order each item.

Name your portal editor, the person who approves platform prices and can consult your accountant, and the kitchen lead who can confirm allergens and cross-contact. For any availability change, give the local effective time and the date when the kitchen should recheck it. Please confirm the storefront's current eligibility in your partner account.

The fixed fee for one agreed storefront round is {{ money(params.round_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will agree which rows are included before starting.

Use our agreed private channel. A confirmation or reference is enough for account access and eligibility. Please keep passwords, one-time codes and bank details in your own systems.
