# A notification moves a date after its reminder is prepared, and the next date still follows the rule

Scenario `a-date-moves` (tests/2-a-date-moves.yaml), 13 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Shop and establishment licence: due 22 February 2027

- Story date: 2027-02-02 10:20
- To: rekha@lotuslane.example
- From: con_desk
- About: rc_item Shop and establishment licence
- Purpose: service
- Prepared by: step 1: the workflow reminder-run ran
- Released by: step 4: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> Shop and establishment licence (Municipal shops office) is due on 22 February 2027, and we have no acknowledgement for it yet.
>
> Your list names no documents for this item, so ask whoever files it for you what it needs.
> We read this date on https://shops.example/renewal on 30 January 2027.
>
> When it is done, reply with the acknowledgement number or the licence number, and the day it was done, and we will keep it and stop reminding you. We do not file for you; your accountant or you do.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 2. Monthly GST return: still due 19 March 2027

- Story date: 2027-03-05 10:10
- To: rekha@lotuslane.example
- From: con_desk
- About: rc_item Monthly GST return
- Purpose: service
- Prepared by: step 9: the workflow reminder-run ran
- Released by: step 10: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Rekha Nair,
>
> Monthly GST return (GST portal) is due on 19 March 2027, and we still have no acknowledgement for it.
>
> Your list names no documents for this item, so ask whoever files it for you what it needs.
> We read this date on https://gst-calendar.example/returns on 30 January 2027.
>
> If it has been done, reply with the acknowledgement number and the day. If not, now is the time to give the documents it needs to whoever files it for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
