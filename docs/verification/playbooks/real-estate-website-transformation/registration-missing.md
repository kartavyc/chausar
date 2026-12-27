# A broker's registration is missing, and their sheet lacks a column

Scenario `registration-missing` (tests/registration-missing.yaml), 24 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Your listing sheet listings-new.csv: some rows need a change

- Story date: 2027-01-04 10:20
- To: nikhil@nashikroadrealty.example
- From: con_desk
- About: re_broker Nashik Road Realty
- Purpose: service
- Prepared by: step 15: the workflow take-listings ran
- Released by: step 16: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Nikhil Bhosale,
>
> We could not read listings-new.csv as it is, so nothing from it was used. Here is what needs a change:
>
> - The file does not have the columns "RERA", "Needs RERA" that files of this kind have had.
>
> Please change the sheet as listed and send the whole of it again. The rows that were fine are read again with it, so nothing is lost.
>
> Regards,
> Neha Kulkarni
> Chhaya Web Desk

---

## 2. The walkthrough of college-3bhk: the room sheet needs a change

- Story date: 2027-01-05 10:10
- To: anil@godavarihomes.example
- From: con_desk
- About: re_listing college-3bhk
- Purpose: service
- Prepared by: step 19: the workflow take-walkthrough ran
- Released by: step 20: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anil Patwardhan,
>
> Thank you for the photos of college-3bhk. We could not use the room sheet with them as it is, so nothing was put in the walkthrough yet. Here is what needs a change:
>
> - Row 2: the way to "terrace" leads to no other room on the sheet.
> - Row 3: say where the way to living is on the photo, as two numbers from 0 to 100, such as kitchen@78 52.
>
> Please send the corrected sheet with the same photos. The walkthrough shows only your own photos, in the order you give, and the ways between rooms that you mark.
>
> Regards,
> Neha Kulkarni
> Chhaya Web Desk
