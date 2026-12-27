# Competitor and market monitoring desk: what the check proves

The playbook `playbooks/competitor-and-market-monitoring` passes `chausar playbook check` with no errors, no warnings and nothing blocked. Its seven scenarios run in one throwaway engine with a scripted model. Every business, rival, page and person is invented, and nothing left the machine. No account is connected: pages are read by the desk's reader and saved copies are kept as files.

- `the-story.md`: a skin-care brand found on its own contact page, from the first note to the invoice. Nine page captures; five are kept and four are set aside with their reasons, and the brief counts all nine so that nothing is unexplained.
- `details-missing.md`: clients short of a rival, over the plan's cap, with the wrong count or no reader are not started. Private access, review changes and share advice disqualify.
- `same-capture-twice.md`: the same page twice is kept once; every run repeated changes nothing; a month has one brief.
- `forbidden-request.md`: a request to join a rival's private group under a made-up name is declined after the first note.
- `quiet-month.md`: a month with no change still gets a brief that says so.
- `each-check.md`: every rule check on a failing and a passing record, and the keep guard of a suggestion.
- `accusing-words.md`: a line with an accusing word holds the brief back.

What is not covered: no real page was read and no real site's rules were checked. Whether reading a given site is allowed is the owner's to check; it is listed under `check_before_relying`. The playbook does not send alerts the day a page changes.

Each protection was taken out once in a scratch copy and the check then failed, for 25 of 26 (log: target/batch-c2/mut_cm2.log, run with the check program places). Not caught by any scenario: the "still a draft?" condition in monthly-billing. It only matters for a run stopped between issuing the invoice and writing its letter, which a scenario cannot stop halfway. The cap on rivals is enforced by the guard on `start` and is caught; the workflow no longer repeats it.
