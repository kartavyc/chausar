# The same list arrives twice, then a list that repeats a line, then a list that overlaps the first

Scenario `same-list-twice` (tests/6-same-list-twice.yaml), 19 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read list-repeats.csv

- Story date: 2027-03-26 10:20
- To: pramod@kothrudiron.example
- From: con_desk
- About: rc_client Kothrud Ironworks
- Purpose: service
- Prepared by: step 11: the workflow take-register ran
- Released by: step 12: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Pramod Gadgil,
>
> We could not read list-repeats.csv, which we took to be your list of registrations, licences and filings. Nothing from it was kept, and no date has been put in your calendar from it.
>
> - Row 5: it has the same Item and Next date or end date as row 4.
>
> Please correct it and send it again. A sheet that is nearly right is still refused whole, because a missing line would be a date nobody reminds you of, without anyone seeing it.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
