---
id: setup-pack
title: Storefront setup and signup pack
channel: document
audience: client
purpose: Give the owner copy, catalogue instructions and a repeatable storefront test.
subject: "Your storefront setup pack for {{ fields.shop_name }}"
approval: always
variables: [fields, pack]
---
# Set up {{ fields.shop_name }} on your own device

{{ fields.contact_name }}, use the Business app you operate for the shop. Leave sign-in codes and recovery details on the device. Match the display name to the shop sign and enter the current public details. Use the hours and pickup note you confirmed.

- Hours. {{ fields.hours }}
- Pickup. {{ fields.pickup }}

## Catalogue

{{#each fields.catalogue}}- {{ item.name }}. {{ item.description }} Display price {{ item.display_price }}. Match the item to image reference {{ item.photo_ref }} before adding it.
{{/each}}
Check each item's description, price display and photo on the customer view. Leave a sold-out or uncertain item off the catalogue until you can confirm it.

## Replies and labels

{{#each pack.replies}}- {{ item.shortcut }}. {{ item.text }}
{{/each}}
**Greeting**

{{ pack.greeting }}

**Away message**

{{ pack.away }}

Try one enquiry on a shop-controlled test device. Label it New, then Quoted when you reply, Paid only after payment is confirmed, and Follow-up if there is an open step. Check the away text against the opening schedule and play the test back to the person who covers the next shift.

## Optional offer signup

{{ pack.consent }}

Put the question on its own beside an unchecked choice on the shop form, or show it before accepting an affirmative in-store signup. Keep the signup optional. Record the channel, language, exact wording, affirmative choice, time and evidence reference under a stable contact key. Keep the actual contact details and signup proof with the shop. A general order enquiry or a saved number belongs outside the offers list.

Keep a shop-level stop list. If someone asks to stop in their own words, use their existing key and record when and where they asked. Apply the stop on the sending device and compare the live list just before each manual pilot. Save redacted proof for profile, catalogue, replies, greeting, away message, labels and the stop test before you mark the setup complete.
