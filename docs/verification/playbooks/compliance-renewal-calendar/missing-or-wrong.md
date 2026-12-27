# A list with a blank date, a list with words where a date should be, a date read with nothing to show for it, an item closed with no number

Scenario `missing-or-wrong` (tests/5-missing-or-wrong.yaml), 37 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read blank-date.csv

- Story date: 2027-03-25 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: rc_client Lotus Lane Printers
- Purpose: service
- Prepared by: step 4: the workflow take-register ran
- Released by: step 5: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read blank-date.csv, which we took to be your list of registrations, licences and filings. Nothing from it was kept, and no date has been put in your calendar from it.
>
> - Row 2, column "Next date or end date": The date is empty, and every registration, licence or filing needs it.
>
> Please correct it and send it again. A sheet that is nearly right is still refused whole, because a missing line would be a date nobody reminds you of, without anyone seeing it.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 2. We could not read wrong-words.csv

- Story date: 2027-03-26 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: rc_client Lotus Lane Printers
- Purpose: service
- Prepared by: step 9: the workflow take-register ran
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> We could not read wrong-words.csv, which we took to be your list of registrations, licences and filings. Nothing from it was kept, and no date has been put in your calendar from it.
>
> - Row 2, column "Next date or end date": "after Diwali" is not a date.
>
> Please correct it and send it again. A sheet that is nearly right is still refused whole, because a missing line would be a date nobody reminds you of, without anyone seeing it.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
