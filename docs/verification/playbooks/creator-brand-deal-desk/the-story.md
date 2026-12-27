# Creator brand-deal desk verification

The Round B prebuilt CLI ran the strict check with throwaway Chausar and Codex homes and fictional records. It reported **pass, zero errors, zero warnings and zero blocked checks**.

| Scenario | Assertions passed | Evidence |
| --- | ---: | --- |
| `pilot` | 61 | The quote separates creation and paid use. The creator confirms exact terms and accepted versions. The desk fee bills once. Finance receives two reminders with the recalculated balance. A dispute holds the next draft, and a cleared credit makes a pending reminder stale. |
| `unclear-terms` | 15 | Counsel-required terms, missing usage expiry and a same-day conflict with an independently recorded exclusivity window hold the quote. Incomplete invoice routing is refused. |
| `duplicate-evidence` | 12 | Case-insensitive repeats of an enquiry and invoice number, and duplicate slots in the signed schedule, produce no extra quote, handoff approval or finance email. |
| `permissioned-enquiry` | 13 | The confirmed referral receives one reply through the desk mailbox. The unconfirmed introduction receives none. |

The pilot fixture prices production at ₹26,000 and paid use at ₹6,000, for ₹32,000 before applicable tax. The separate desk service fee is ₹4,800. For the sponsor invoice, ₹30,000 less ₹10,000 cleared gives ₹20,000 outstanding. After another ₹7,500 clears, the balance is ₹12,500. When the remaining ₹12,500 clears, the test verifies the draft is blocked and the sent count stays at two.

The pilot fee and cost figures are fixture assumptions, with no price default. The business worksheet specifies how to replace estimated review time, administration time, hourly cost and compute cost. The owner confirms local disclosure, rights clauses, invoice tax and withholding before relying on them. The creator still reviews conflicts, signs, posts, invoices, reconciles credits and handles escalations in their own systems.

## Correspondence

All messages below came from the simulator. The scenarios stood in for the owner at each approval. The third finance reminder was blocked before release.

### Payment status for CC-118

- 2026-12-16 15:40 from `con_cardamom, which belongs to Cardamom Counter Studio` to `payables@juniper-jars.example`
- step 20: the workflow payment-round ran
- step 22: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello,
>
> I’m checking payment for invoice CC-118 to Juniper Jar Foods Private Limited, issued 1 December 2026 and due 15 December 2026. The invoice total was ₹30,000. I’ve matched ₹10,000 in cleared credits. The balance in my records is ₹20,000.
>
> Could you confirm that finance has everything it needs to process the balance and let me know the expected payment date? If payment has already left, please share the remittance reference so I can match it.
>
> Thank you,
> Isha Sen
> Cardamom Counter Studio

### Payment status for CC-118

- 2026-12-22 10:10 from `con_cardamom, which belongs to Cardamom Counter Studio` to `payables@juniper-jars.example`
- step 31: the workflow payment-round ran
- step 32: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello,
>
> I’m checking payment for invoice CC-118 to Juniper Jar Foods Private Limited, issued 1 December 2026 and due 15 December 2026. The invoice total was ₹30,000. I’ve matched ₹17,500 in cleared credits. The balance in my records is ₹12,500.
>
> Could you send an updated payment date and tell me whether anything is holding up approval? If payment has already left, please share the remittance reference so I can match it.
>
> Thank you,
> Isha Sen
> Cardamom Counter Studio

### A desk pilot for Gallery Apron Studio

- 2027-01-01 10:10 from `con_creator_desk` to `enquiries@gallery-apron.example`
- step 5: the workflow answer-creators ran
- step 7: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello,
>
> You asked to hear about the brand-deal desk for Gallery Apron Studio. We start with one sponsorship you already have in your inbox. The pilot checks what the brand wants to use, which dates might overlap another deal, and what the sponsor needs before its finance team can pay.
>
> If you want to discuss a pilot, reply with the format planned for the sponsorship and the stage it has reached. A short description is enough for the first conversation. Please keep unredacted contracts and financial details in your own files.
>
> If you would rather not hear from the desk again, reply stop.
