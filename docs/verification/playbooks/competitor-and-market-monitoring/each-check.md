# Each check passes what it should and stops what it should

Scenario `each-check` (tests/each-check.yaml), 36 steps passed. No message left the stand-in mailbox in this scenario; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: Every rule check is run on a capture or suggestion that breaks it and on one that keeps it: no saved copy, no day, no address, a site that forbids reading or was not looked at, a login page, a similarly named firm, another client's rival, a dropped rival, a stale or future date, a price with no currency or a zero price, a change with no before, and a capture with no words. A suggestion with no evidence, evidence that is unchanged, from another client or not checked cannot be kept. The two message checks fail a letter without the label and pass a letter without accusations.

