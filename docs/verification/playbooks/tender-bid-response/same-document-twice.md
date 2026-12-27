# The same document listed twice is kept once, and a repeat run changes nothing

Scenario `same-document-twice` (tests/same-document-twice.yaml), 25 steps passed. No message left the stand-in mailbox in this scenario; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: A checklist pasted twice keeps each document once and sets the repeats aside. Checking again at once and the next day changes nothing; with no price sheet the bid is not ready and no pack is made, however often hand-over is run; a bid far from its closing day gets no reminder. Nothing is sent.

