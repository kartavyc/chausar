---
id: brand-proposal
title: "Proposal to a brand"
channel: email
audience: prospect
purpose: "What the desk would do for a brand that described its campaign, who sees what, what it needs from the brand and what it costs, at the owner's prices."
subject: "How we would run your creator campaign"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for telling us about {{ fields.product? }}. Here is how we would run the campaign.

1. We write the brief with you: what the post should show, what creators may and may not say, the hashtags, your link and promo code, the dates and the ad label every post must carry. You approve it before anyone is asked.
2. We find creators from public profiles and the creators' own published business addresses, check their reach with where each figure came from and on what date, and send you the shortlist. We write to nobody until you have approved who.
3. Each creator is asked once, politely, by us, and told it is paid work. Fee, usage rights, dates and the ad label are put in writing and the creator agrees to those exact words before any work starts.
4. Every post is followed from draft to your approval to the live link. {{ params.rounds_included }} rounds of changes on each draft are included. We check the ad label in the draft and a person checks it again on the live post.
5. We ask each creator for the post's figures twice after it goes live, and keep each one with its source and the date it was true. We never estimate a figure ourselves.
6. You get an update every week and a final report that says what was done and what we could not check.

What you see: each creator's handle, drafts, live links and figures with their source. You do not see creators' contact details. Each creator's fee is shown to you only as one total, unless that creator agreed to you seeing it. Creators never see your budget or what any other creator is paid.

What we need from you: the product, your approval of the drafts in the time you tell us, and a part of the creator budget paid before creators post, so no creator is waiting on money. We prepare what each creator is owed and pay each one on the agreed day from that advance, and you see what was paid.

Price

{{ money(params.campaign_fee) }} for the campaign, plus {{ money(params.per_creator_fee) }} for each creator who completes every post in their agreement.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to both.{{/if}} Creator fees are separate: they are agreed with each creator, and you carry them. We cannot tell you in advance what a campaign will reach; the report shows what the figures were and where each came from.

If you would like to go ahead, reply and say so.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us again, reply "stop".
