---
id: advance-request
title: "Asking the brand for the creators' advance"
channel: email
audience: client
purpose: "Sent once, when every creator asked has agreed or the owner closes recruiting. Names the creators by handle, the creators' fees as one total, how much is needed now and by which day, where to pay and what to quote, that it is passed on in full and is not our fee, and the rest and when it is asked for. A creator's own fee is named only when that creator agreed that the brand may see it."
subject: "The creators' advance for {{ fields.name }}: {{ money(request.now) }} by {{ date(request.by) }}"
approval: always
variables: [fields, params, brand, request, today]
---
Hello {{ brand.contact_name? }},

Every creator you approved for {{ fields.name }} has agreed to their terms. They are:
{{#each request.handles}}- {{ item }}
{{/each}}
Their fees come to {{ money(request.total) }} in all. Under our terms each creator is paid part of their fee before they post. Together that part is {{ money(request.now) }}, and we ask you to send it by {{ date(request.by) }}, before the first creator is due to start.

No creator is told to start, and none is paid, until it has reached us.

To pay, use {{ params.payment_details }} and quote {{ fields.name }}.

The money is passed on to the creators in full. It is not our fee: our own fee is on a separate invoice, after the campaign.
{{#if request.shared}}
These creators agreed that you may see their fee:
{{#each request.shared}}- {{ item.handle }}: {{ money(item.fee) }}
{{/each}}{{/if}}
The rest of the creators' fees, {{ money(request.rest) }}, is paid after each creator's posts are checked live. We will ask you for it in a separate note, by {{ date(request.rest_by) }} at the latest.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
