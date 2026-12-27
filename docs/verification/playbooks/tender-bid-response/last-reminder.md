# A bid one day from closing gets the last reminder once

Scenario `last-reminder` (tests/last-reminder.yaml), 8 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: A bid still being worked on that closes tomorrow and has had no reminder gets the last reminder, and running again sends nothing.

---

## 1. Hardware fittings bid closes on 2 February 2027

- Story date: 2027-02-01 10:40
- To: anand@anandhardware.example
- From: con_desk
- About: tb_bid Hardware fittings bid
- Purpose: service
- Prepared by: step 1: the workflow remind-deadlines ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Anand Joshi,
>
> This is a reminder that Hardware fittings bid closes on 2 February 2027.
>
> Documents still not checked: 1. Please send what is missing or tell us what is holding it up. Your price sheet is not checked yet; the total on it is yours to choose and we add up the lines. Once the pack is ready you sign and upload it yourself. A portal can be slow on the last day, so please do not leave the upload to the last hour.
>
> If you have decided not to bid, reply and say so, and I will close the bid.
>
> Regards,
> Nandini Kulkarni
> Bidfile Support
>

