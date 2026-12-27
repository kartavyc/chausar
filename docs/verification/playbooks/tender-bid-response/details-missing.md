# A client or a bid that is not ready is not taken on

Scenario `details-missing` (tests/details-missing.yaml), 25 steps passed. No message left the stand-in mailbox in this scenario; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, answers and addresses out of one), its answers are scripted in the scenario file. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

What it proves: Clients missing the name on their papers, a reader or an address are not started and the start guard refuses them. A form with one answer is reported as missing the rest. A request for an invented document, inside knowledge of a bid or a shared price each disqualifies; a firm with a bid, a supply and a city qualifies and one with nothing named does not. A bid that closes in one day is turned down before the scout reads it. No message is sent.

