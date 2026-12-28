---
id: campaign-copy
title: Exact customer-facing pilot copy
channel: whatsapp
audience: client_customer
purpose: Prepare one promotional draft for the shop owner's review and manual release.
subject: "{{ fields.label }}"
approval: always
variables: [fields, shop]
---
{{ shop.shop_name }}

{{ fields.offer }}

{{ fields.action_line }}

{{#if fields.language == 'hi'}}आपने WhatsApp पर हमारे ऑफ़र पाने के लिए सहमति दी थी। ऑफ़र संदेश बंद करने के लिए STOP लिखकर जवाब दें।{{else}}You asked for our offers on WhatsApp. Reply STOP to stop getting offer messages.{{/if}}
