---
id: balance-request
title: "Asking the brand for the rest of the creators' fees"
channel: email
audience: client
purpose: "Sent once, before the first balance to a creator is due, if nothing has asked the brand for the rest. One total for the rest, the day it is needed by, where to pay and what to quote, and that it is passed on in full and is not our fee."
subject: "The rest of the creators' fees for {{ fields.name }}: {{ money(request.rest) }} by {{ date(request.rest_by) }}"
approval: always
variables: [fields, params, brand, request, today]
---
Hello {{ brand.contact_name? }},

The creators' posts for {{ fields.name }} are being checked live, and the first creator's balance falls due soon. The creators are:
{{#each request.handles}}- {{ item }}
{{/each}}
The rest of their fees comes to {{ money(request.rest) }} in all, after the advance you have paid. We ask you to send it by {{ date(request.rest_by) }}.

To pay, use {{ params.payment_details }} and quote {{ fields.name }}.

The money is passed on to the creators in full. It is not our fee: our own fee is on a separate invoice.
{{#if request.shared}}
These creators agreed that you may see their fee:
{{#each request.shared}}- {{ item.handle }}: {{ money(item.fee) }}
{{/each}}{{/if}}
Regards,
{{ params.owner_name }}
{{ params.business_name }}
