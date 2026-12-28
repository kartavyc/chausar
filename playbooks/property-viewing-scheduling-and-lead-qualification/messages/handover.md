---
id: handover
title: Private viewing pilot handover
channel: document
audience: client
purpose: Reconcile the enquiries, diary and host outcomes for the entire bounded pilot register.
subject: Viewing pilot handover for {{ fields.label }}
approval: always
variables: [fields, result]
---
# Viewing pilot handover

**{{ fields.label }}**

This snapshot covers the desk’s agreed pilot register. Compare it to the inbound source export and host diary before accepting the revision. An enquiry can create another approved block when the broker replaces a cancelled or rescheduled viewing.

## Enquiry register

- **{{ result.enquiries }}** canonical enquiries in the register, including **{{ result.suitable }}** matches, **{{ result.clarify }}** awaiting clarification, **{{ result.mismatch }}** with an objective mismatch and **{{ result.unassessed }}** unassessed.
- **{{ result.booked_enquiries }}** distinct enquiries linked to an approved viewing block. This includes blocks later cancelled or moved.
- **{{ result.first_replies }}** enquiries with an attributable first-reply time.{{#if result.first_replies > 0}} Median interval for the recorded pairs is **{{ result.median_reply }}**.{{else}} The pilot has no verified first-reply interval.{{/if}} Check missing receipts against the source inbox before using this to compare shifts.

## Approved blocks

Of **{{ result.approved }}** approved blocks, the host verified **{{ result.attended }}** attended and **{{ result.no_show }}** missed. The diary records **{{ result.cancelled }}** cancelled and **{{ result.reschedule }}** retired after a change request. **{{ result.future }}** are still open before the viewing window ends, and **{{ result.unresolved }}** are past the viewing window without an outcome.

Compare attendance only among blocks the host classified as attended or missed. Review every unresolved block with the host. Use the private diary to reconcile permission, duplicate or access holds. The counts here contain no contact details.

## Decision for the next pilot

Verify receipt coverage, host capacity and the dates in scope with the nominated broker lead. Agree a named owner for each exception. Record the exact accepted report revision and date, or return the unresolved source references for correction.
