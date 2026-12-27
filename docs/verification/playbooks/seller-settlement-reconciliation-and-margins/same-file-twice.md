# A seller sends the same file twice, then a file that repeats rows

Scenario `same-file-twice` (tests/same-file-twice.yaml), 18 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read bank-october-doubled.csv

- Story date: 2027-01-17 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_seller Lotus Lane Crafts
- Purpose: service
- Prepared by: step 15: the workflow take-file ran
- Released by: step 16: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read bank-october-doubled.csv, which we took to be your bank file. Nothing from it was kept, and no figure has been worked out from it.
>
> - Row 6: it has the same Txn Date and Narration and Ref No as row 5.
>
> Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
