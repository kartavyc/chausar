# Each check passes what it should and stops what it should

Scenario `each-check` (tests/each-check.yaml), 45 steps passed. No message left the stand-in mailbox in this scenario; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: Every rule check is run on a record that breaks it and on one that keeps it: a bid with too few days left, a document with no file, a picture instead of a PDF, a file over the portal's limit or with no size, a document that expires before the bid closes and stays valid, a name that differs (and one that differs only in capitals, which passes), a document on another client's bid, a price sheet whose lines do not add up or has no total or that the client did not choose, a reminder that is due, one already sent and one not yet due, a letter that promises a win and one that does not say the client signs and uploads. A bid cannot be called ready with an open document, no checked document, no checked price sheet or counts never written, and cannot be called submitted without the acknowledgement or handed over before it is ready.

