# A month with files missing, and files that do not fit

Scenario `files-missing-or-wrong` (tests/files-missing-or-wrong.yaml), 41 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read bank-wrong-columns.csv

- Story date: 2027-01-04 10:20
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_seller Lotus Lane Crafts
- Purpose: service
- Prepared by: step 6: the workflow take-file ran
- Released by: step 7: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read bank-wrong-columns.csv, which we took to be your bank file. Nothing from it was kept, and no figure has been worked out from it.
>
> - The file does not have the columns "Txn Date", "Narration", "Ref No", "Dr/Cr Amount", "Balance" that files of this kind have had.
> - The file has columns that files of this kind have not had: "Date", "Paid", "Reference".
>
> Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 2. We could not read bank-bad-row.csv

- Story date: 2027-01-05 10:20
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_seller Lotus Lane Crafts
- Purpose: service
- Prepared by: step 9: the workflow take-file ran
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read bank-bad-row.csv, which we took to be your bank file. Nothing from it was kept, and no figure has been worked out from it.
>
> - Row 6, column "Dr/Cr Amount": "three thousand" is not an amount that can be read for certain.
>
> Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 3. Amazon, October 2026: files still needed

- Story date: 2027-01-06 10:20
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_month 2026-10
- Purpose: service
- Prepared by: step 12: the workflow close-month ran
- Released by: step 13: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> To reconcile October 2026 on Amazon we are still waiting for:
>
> - the settlement report (the flat file, version 2)
> - the orders report
> - your bank statement, running to the tenth of the following month
>
> They were due on 20 November 2026. Please download the reports from your seller account, and the statement from your bank, and reply with each as it is; we read the file you send, with a layout the owner confirms with you. Until all of them are here we will not report the month, because a report with a file missing would show payouts without orders or orders without payouts.
>
> If you cannot get one of them, tell us which and why, and Isha Kulkarni will decide whether to report the month without it or hold it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 4. Amazon, October 2026: files still needed

- Story date: 2027-01-14 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_month 2026-10
- Purpose: service
- Prepared by: step 20: the workflow close-month ran
- Released by: step 21: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> To reconcile October 2026 on Amazon we are still waiting for:
>
> - the settlement report (the flat file, version 2)
> - the orders report
> - your bank statement, running to the tenth of the following month
>
> They were due on 20 November 2026. Please download the reports from your seller account, and the statement from your bank, and reply with each as it is; we read the file you send, with a layout the owner confirms with you. Until all of them are here we will not report the month, because a report with a file missing would show payouts without orders or orders without payouts.
>
> If you cannot get one of them, tell us which and why, and Isha Kulkarni will decide whether to report the month without it or hold it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 5. We could not read fee-card-fifteen.csv

- Story date: 2027-01-15 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_seller Lotus Lane Crafts
- Purpose: service
- Prepared by: step 31: the workflow take-file ran
- Released by: step 32: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read fee-card-fifteen.csv, which we took to be your rates file. Nothing from it was kept, and no figure has been worked out from it.
>
> - "Commission %" for LOT-A is "fifteen", which we cannot read as a percentage with certainty. Write it as 15, 15% or 15.5, and a figure under 1 with its % sign.
>
> Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk

---

## 6. We could not read fee-card-point-fifteen.csv

- Story date: 2027-01-16 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: ss_seller Lotus Lane Crafts
- Purpose: service
- Prepared by: step 34: the workflow take-file ran
- Released by: step 35: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read fee-card-point-fifteen.csv, which we took to be your rates file. Nothing from it was kept, and no figure has been worked out from it.
>
> - "Commission %" for LOT-A is "0.15", which we cannot read as a percentage with certainty. Write it as 15, 15% or 15.5, and a figure under 1 with its % sign.
>
> Please download it again from your seller account, or correct it, and send it again. A file that is nearly right is still refused whole, because a few rows missing would make every total wrong without anyone seeing it.
>
> Regards,
> Isha Kulkarni
> Tallyfold Seller Desk
