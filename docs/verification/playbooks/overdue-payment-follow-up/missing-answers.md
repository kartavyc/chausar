# A list with a missing email and onboarding answers with gaps

Scenario `missing-answers` (tests/missing-answers.yaml), 9 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Your invoice list as we have it: please confirm

- Story date: 2027-01-30 10:20
- To: sunil@patilpackaging.example
- From: con_desk
- About: od_client Patil Packaging
- Purpose: service
- Prepared by: step 1: the workflow invoice-intake ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunil Patil,
>
> We have imported your list. Here is each invoice as we hold it:
>
> - PP-301, Gokul Traders: ₹22,000 still owed, due 11 November 2026. No contact email in your list, so we cannot remind until you send one.
> - PP-302, Sai Plastics: ₹18,000 still owed, due 19 November 2026. Contact: Anita Joshi, anita@saiplastics.example.
>
> Please reply with the invoice numbers whose contacts we may write to. We will write to no one else.
>
> Regards,
> Priya Nair
> Ledgerline Services
