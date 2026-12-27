---
id: post-changed
title: A post you said yes to has changed
channel: email
audience: client
purpose: Tells the shop which post no longer stands, why, and shows the post as it now reads, so the shop can say yes again.
subject: "A post for {{ datetime(fields.publish_on) }} needs your yes again"
approval: always
variables: [fields, params, shop, reason]
---
Hello {{ shop.contact_name? }},

The post planned for {{ datetime(fields.publish_on) }} on {{#if fields.channel == 'instagram' }}Instagram{{else}}Facebook{{/if}} is no longer the one you said yes to, so it will not go out as it stands.

{{#if reason == 'offer'}}Your offer changed. The post quoted this: {{ fields.offer_ref }}. Your offer now reads: {{ shop.offer_now }}. We will write the post again with the new offer and show it to you before it goes.{{else}}The words of the post were changed after you read them. We will show it to you again, as it now reads, in the next list we send.{{/if}}

Your yes to your other posts stands. Nothing needs doing from you until the new list arrives.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
