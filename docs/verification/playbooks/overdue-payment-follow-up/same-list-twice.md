# A client sends the same invoice list twice

Scenario `same-list-twice` (tests/same-list-twice.yaml), 7 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Your invoice list as we have it: please confirm

- Story date: 2027-01-30 10:30
- To: vinod@kalefabrics.example
- From: con_desk
- About: od_client Kale Fabrics
- Purpose: service
- Prepared by: step 1: the workflow invoice-intake ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Vinod Kale,
>
> We have imported your list. Here is each invoice as we hold it:
>
> - KF-11, Mehta Garments: ₹15,000 still owed, due 4 November 2026. Contact: Rina Mehta, rina@mehtagarments.example.
> - KF-12, Shah Exports: ₹26,000 still owed, due 14 November 2026. Contact: Arjun Shah, arjun@shahexports.example.
>
> Please reply with the invoice numbers whose contacts we may write to. We will write to no one else.
>
> Regards,
> Priya Nair
> Ledgerline Services

---

## 2. Your invoice list as we have it: please confirm

- Story date: 2027-01-31 10:30
- To: vinod@kalefabrics.example
- From: con_desk
- About: od_client Kale Fabrics
- Purpose: service
- Prepared by: step 4: the workflow invoice-intake ran
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Vinod Kale,
>
> We have imported your list. Here is each invoice as we hold it:
>
> - KF-11, Mehta Garments: ₹15,000 still owed, due 4 November 2026. Contact: Rina Mehta, rina@mehtagarments.example.
> - KF-12, Shah Exports: ₹26,000 still owed, due 14 November 2026. Contact: Arjun Shah, arjun@shahexports.example.
>
> KF-11 appears more than once in your list. We have kept it once.
>
> KF-12 appears more than once in your list. We have kept it once.
>
> Please reply with the invoice numbers whose contacts we may write to. We will write to no one else.
>
> Regards,
> Priya Nair
> Ledgerline Services
