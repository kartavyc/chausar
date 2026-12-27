# Bid pack desk: what the check proves

The playbook `playbooks/tender-bid-response` passes `chausar playbook check` (the `places` build) with no errors, no warnings and nothing blocked. Its eight scenarios, 231 steps in all, run in one throwaway engine with a scripted model. Every firm, bid, document and person is invented and nothing left the machine. No portal is connected: the client signs and uploads itself, and the desk never holds a certificate or a login.

- `the-story.md`: a stationery maker's first GeM bid, from the first note to the invoice. Two of five documents go back once with a reason, the price sheet comes late, one reminder goes, the pack is handed over, the client's acknowledgement is noted and the pack is billed once.
- `details-missing.md`: clients short of the name on their papers, a reader or an address are not started; an invented document, inside knowledge or a shared price disqualifies; a bid closing in one day is turned down.
- `same-document-twice.md`: a checklist pasted twice keeps each document once; repeated checks, hand-overs and reminders change nothing.
- `forbidden-request.md`: a request for an invented experience certificate and the other bidders' prices is declined after the first note.
- `bad-files.md`: no file, a picture, an oversize file, another client's document and two bad price sheets are each rejected with a reason in one letter.
- `last-reminder.md`: the last reminder goes once.
- `pack-guards.md`: a pack letter that would repeat a promise is held; a bid with a pack makes no second.
- `each-check.md`: every rule check on records that fail it and records that pass, and the guards on ready, handed over and submitted.

What is not covered: no real bid document, portal or file was read, and the scout's reading of a bid is scripted. The earnest money and the exemption for small enterprises, the purchase preference and whether a fee that depends on winning is allowed were not checked in current official text; they are in `check_before_relying`. The reminders are by day, not by hour; nothing checks the digital signature or the upload.

Each protection was taken out once in a scratch copy and the check run: 40 of 41 made a scenario fail (log: `target/batch-c2/mut_tb2.log`, run with the check program `places`). The one not caught: the use of `customer_signs` inside the hand-over workflow, because the pack letter's own template always carries the sentence; the rule itself is caught in `each-check`. Two guards in the hand-over workflow overlap (a bid must be ready, and a pack must not exist); each is caught by a scenario that isolates it. The mutations were run before the last wording changes to two reasons and to the reminder letter.
