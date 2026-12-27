# Files that cannot be used: unreadable, columns changed, another business, a kind the desk does not read

Scenario `wrong-files` (tests/wrong-files.yaml), 20 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. We could not read register-nov-new.csv

- Story date: 2027-01-11 10:10
- To: zainab@bombaybolt.example
- From: con_desk
- About: si_refused register-nov-new.csv
- Purpose: service
- Prepared by: step 9: the workflow take-file ran
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Zainab Merchant,
>
> We could not read register-nov-new.csv, which you sent as your purchase register for November 2026. Nothing from it was kept, and nothing has been checked against it.
>
> - The file does not have the column "Taxable Value" that files of this kind have had.
> - The file has a column that files of this kind have not had: "Assessable Value".
>
> Please download it again and send it as it comes from your software or the portal, without changing it. A file is read whole or not at all, because a few rows left out would make every total wrong without anyone seeing it.
>
> Regards,
> Hetal Desai
> Khata Check Services
