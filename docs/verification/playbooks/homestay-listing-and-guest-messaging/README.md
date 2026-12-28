# Homestay pilot verification

The strict playbook check ran against an isolated local engine with fictional evidence, calendars and mailboxes. It passed with zero errors, warnings or blocked checks.

| Scenario | Passed | Evidence |
| --- | ---: | --- |
| Paperbark pilot | 61 | Duplicate intake produced one case. The enquiry, verified booking and verified amenity received different approved emails from the property mailbox. A mismatched public listing was held. The corrected listing was verified, and two invoice runs produced one local draft for the sample fee. |
| Cancellation and calendar change | 25 | Both the cancelled ledger and the changed second calendar invalidated existing drafts. Attempted approvals left the outbox empty. Both cases reached the owner queue with the reason. |
| Wrong property and missing evidence | 22 | An overlapping booking reference, missing dates, another property's amenity, an unavailable property mailbox and a complaint went to the duty host. No guest messages left. |

The exact synthetic outputs are in [correspondence](correspondence.md) and [the listing packet](paperbark-listing-packet.md). The dashboard counted only email replies with confirmed Outreach receipts. The engine drafted the pilot invoice after the handoff month ended and did not issue it.

The host supplies and refreshes booking and calendar observations, updates the live platform listing, verifies the customer view and responds in platform-only conversations. The desk does not handle rates paid by guests, booking changes, refunds or entry arrangements. The owner confirms current platform terms, local registration, taxes and guest-data handling before relying on the service.

The sample fee is an installation input. Sample workload, handling time, tooling and labour figures are estimates. Measure them with the original message counts and time logs from the first pilots. The knowledge sources are recorded in the manifest, and uncertain points for the service owner to verify are in the business configuration.
