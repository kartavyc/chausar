# Files that cannot be used: unreadable, columns changed, another business, a kind the desk does not read

Scenario `wrong-files` (tests/wrong-files.yaml), 30 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read trial-balance-new.csv

- Story date: 2027-01-12 10:10
- To: mukta@sathe-eng.example
- From: con_desk
- About: mm_refused trial-balance-new.csv
- Purpose: service
- Prepared by: step 9: the workflow take-file ran
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mukta Sathe,
>
> We could not read trial-balance-new.csv, which you sent as your trial balance for November 2026. Nothing from it was kept, and nothing has been worked out from it.
>
> - The file does not have the column "Debit" that files of this kind have had.
> - The file has a column that files of this kind have not had: "Dr Amount".
>
> Please export it again and send it as it comes from your software, without changing it. A file is read whole or not at all, because a few rows left out would make every total wrong without anyone seeing it.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly

---

## 2. We could not read trial-balance-other.csv

- Story date: 2027-01-13 10:10
- To: mukta@sathe-eng.example
- From: con_desk
- About: mm_refused trial-balance-other.csv
- Purpose: service
- Prepared by: step 16: the workflow take-file ran
- Released by: step 17: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mukta Sathe,
>
> We could not read trial-balance-other.csv, which you sent as your trial balance for November 2026. Nothing from it was kept, and nothing has been worked out from it.
>
> - It is the trial balance of "Joshi Auto Components", and your books are kept as "Sathe Engineering". Please send the trial balance of your own business.
>
> Please export it again and send it as it comes from your software, without changing it. A file is read whole or not at all, because a few rows left out would make every total wrong without anyone seeing it.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly

---

## 3. We could not read bank-balances-new.csv

- Story date: 2027-01-14 10:10
- To: mukta@sathe-eng.example
- From: con_desk
- About: mm_refused bank-balances-new.csv
- Purpose: service
- Prepared by: step 25: the workflow take-file ran
- Released by: step 26: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mukta Sathe,
>
> We could not read bank-balances-new.csv, which you sent as your bank balances for November 2026. Nothing from it was kept, and nothing has been worked out from it.
>
> - The file does not have the column "Balance per bank statement" that files of this kind have had.
> - The file has a column that files of this kind have not had: "Closing balance".
>
> Please export it again and send it as it comes from your software, without changing it. A file is read whole or not at all, because a few rows left out would make every total wrong without anyone seeing it.
>
> Regards,
> Rohan Mehra
> Clearbook Monthly
