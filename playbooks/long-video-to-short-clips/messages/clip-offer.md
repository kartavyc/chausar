---
id: clip-offer
title: Scope and quote for a clip pack
channel: email
audience: client
purpose: Set the price and terms before taking the producer's footage.
subject: "A recording clip pack for {{ fields.series_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.producer }},

For the pilot, choose one recording of up to 90 minutes and agree a target of one to six clips with us before editing. Please send the original video by the private route we agree, with written permission for clip reuse from everyone in the material. Send your glossary for names and mixed-language speech, the destination and the name of the person who can approve the pack.

After editing, you receive vertical MP4s, an SRT for each clip, titles and posting copy, and a timestamp index. We include one consolidated round of changes. If we find fewer usable moments than planned, we ask you to agree the shorter pack and fee before you accept it. You decide when and where to publish.

The fee for an accepted pack is {{ money(params.batch_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} Payment is due {{ params.payment_days }} days after the invoice date. The pilot uses original cleared speech only.

If that suits your recording, reply with the brief and preferred private transfer method.

Regards,
{{ params.coordinator }}
{{ params.studio }}
