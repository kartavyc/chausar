---
id: fee-note
title: The fee
channel: email
audience: client
purpose: States the price in the one sentence you approved under Job search, Terms, and asks for a yes. It cannot be written while no price is decided.
subject: "About our fee"
approval: always
variables: [fields, params, said]
---
Hello {{ fields.name }},

You have seen how we work by now: your profile, the jobs we found and the papers we wrote. This is what it costs:

{{ said }}{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}

It is for our help with your search. It does not buy a job or an interview, and nobody can sell you one.

If you agree, answer "yes" and add the postal address and the state for the invoice, which then follows. If you do not, tell us, and we will part as friends; you keep every paper we made for you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
