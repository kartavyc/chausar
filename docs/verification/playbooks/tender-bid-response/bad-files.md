# Files and price sheets that fail are sent back one by one, in one letter

Scenario `bad-files` (tests/bad-files.yaml), 14 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: For one bid, a document with no file, a picture instead of a PDF, a file over the portal's limit and a document recorded for another client are each rejected with their reason, and a price sheet whose lines do not add up and one the client did not choose are rejected. One letter names the four documents. The bid is not ready.

---

## 1. Documents to send again for Polymer sheets bid

- Story date: 2027-02-01 10:20
- To: poly@punepolymers.example
- From: con_desk
- About: tb_bid Polymer sheets bid
- Purpose: service
- Prepared by: step 1: the workflow check-bid ran
- Released by: step 11: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Sunita Rao,
>
> We checked the documents you sent for Polymer sheets bid, which closes on 15 April 2027. These need to be sent again:
> - Pune Polymers experience letter: It is recorded against another client's bid, not this one.
> - Pune Polymers PAN card: No file has been recorded for it, or its type is not known.
> - Pune Polymers cancelled cheque: It is not a PDF, or its size is missing or larger than the portal's limit.
> - Pune Polymers balance sheet: It is not a PDF, or its size is missing or larger than the portal's limit.
>
> When you send the new file, please tell us again the name it is issued to, the day it expires and its size. We will check it the same way. The rest of the documents are not affected.
>
> Regards,
> Nandini Kulkarni
> Bidfile Support
>

