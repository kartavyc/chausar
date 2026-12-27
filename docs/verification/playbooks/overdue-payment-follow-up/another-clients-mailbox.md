# A reminder cannot leave from another client's mailbox

Scenario `another-clients-mailbox` (tests/another-clients-mailbox.yaml), 9 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Invoice OJ-210 from Oak Joinery

- Story date: 2027-01-30 10:10
- To: nisha@laxmiinteriors.example
- From: con_oak, which belongs to Oak Joinery
- About: od_invoice OJ-210
- Purpose: payment_reminder
- Prepared by: step 7: the workflow reminder-run ran
- Released by: step 8: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nisha Desai,
>
> A gentle note from Oak Joinery that invoice OJ-210, dated 1 October 2026, was due for payment on 31 October 2026. The amount still owed is ₹64,000.
>
> If the payment is already on its way, thank you; a reply with the payment reference will help us match it. If you need a copy of the invoice or the delivery note, reply to this email and we will send it.
>
> Regards,
> Farah Shaikh, Accounts
> Oak Joinery
