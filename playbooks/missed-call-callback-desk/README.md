# Missed-call callback desk

The pilot is for a local business that can show when an inbound call was missed, which callers requested a voice callback and who on staff can return it. Chausar collects the evidence, gives the owner a queue to review and reconciles the result. The client uses their phone provider for contact and suppression.

## Set up the pilot

1. Install the playbook and answer the desk mailbox, agreed fee, payment term and tax questions. Review the installed workflows and introduction routine before activating them. Keep each client's records in its own private workspace.
2. Agree one provider account and stable identifiers, a named staff operator, the reporting dates, local quiet hours, caller preference capture and the client’s private delivery route. Have the owner confirm applicable calling, provider and privacy requirements. The linked TRAI listing was identified during research and still needs review.
3. Register the provider's stable missed IDs with the actual source rows. Use one opaque caller alias per desk across all intake lines and staff devices. Keep the provider's alias mapping and diallable information in the provider. Use redacted case labels and source references. Set permit windows with exact dates and offsets, using the overlap of the caller’s permission and staffed hours. Contact through the pilot is limited to voice.
4. Run **Review a single staff callback** while the approved window is open. Check the source material against what the review shows. A release is for one operator and one attempt. Immediately before calling, the operator rechecks the current case, caller-local time, live suppression and prior provider activity. A disconnected provider, uncertain prior action or inability to check suppression holds the release.
5. Apply withdrawals and wrong-party blocks in the provider immediately and run **Record a caller stop**. Remove the affected jobs from the operator’s active work. Use **Reconcile a callback receipt** to record the actual outbound ID and time, a checked no-attempt result or an unresolved incident. Keep uncertain releases blocked and use the same case when evidence is recovered. A connected call can advance to a sourced quote or booking while retaining the original receipt.
6. Run **Build the private callback handover** for the exact export dates. Paste the provider's stable missed IDs, one per line, and cite the export. Compare the report’s exact revision before sharing privately. Record written acceptance and the billed organisation on the desk, move it to Accepted and run **Draft the accepted pilot fee** for the applicable closed month. Verify and issue the single draft in Money. Use the invoice cover note with the actual issued invoice.

The introduction routine works from a private register of recipients who expressly agreed to receive one business introduction. It queues email for a separate Outreach approval. Check the original invitation and expiration at approval.

## Operating limits

- The provider export, source comparison, real phone operation, pre-dial suppression and time checks, CRM evidence, private report handoff and invoice issuance are staff work. This playbook has no automatic dialler, webhook, caller messaging, recording or live provider verification.
- Use one serial operator per provider account. Chausar uses record version checks on releases and receipt edits. The provider must enforce suppression at the moment of contact. Cross-record uniqueness is checked against the full desk register, so unresolved collisions go to the owner. Keep archived history available to the checks and use a bounded pilot within the 1,000-row query limit.
- Keep one canonical desk and caller map for a provider account. An identical provider key on another desk blocks releases. Arrange continuity of the stop register with the owner before any renewed engagement.
- For late-discovered suppression evidence, rerun reconciliation with the same verified receipt to refresh the incident flag before preparing a new report revision. Separately record and investigate any earlier contact before the saved release or past its end.
- Labour, source volume and provider cost are estimates until measured from the baseline export, timed work and the provider invoice. Booking evidence describes an outcome. The fixed fee depends on written handover acceptance.

[Synthetic handover](samples/cedar-quay-handover.md) · [Verification notes](../../docs/verification/playbooks/missed-call-callback-desk/README.md)
