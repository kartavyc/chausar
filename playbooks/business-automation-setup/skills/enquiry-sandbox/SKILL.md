---
name: enquiry-sandbox
description: Map an enquiry form to a tracker and test its row, alert and recovery behaviour on fictional data.
---
# Enquiry sandbox

1. Pick an isolated test form, workbook tab and internal test mailbox. Use the source's immutable submission ID as the key. Qualify it with the source form if it is only unique within a form. Never substitute a name, phone number or a hash of mutable payload fields.
2. Validate allowlisted fields and types before writing. Send invalid rows to a manual exception queue with the key and a reason code. Leave payloads and credentials out of alerts, screens and case evidence.
3. A spreadsheet search followed by an append is unsafe when two workers can see no row at the same time. Use one writer and serial execution with durable deduplication, or a supported atomic unique-key store. Confirm how replays and partial failures interact with the notification step. If the provider will not give the needed guarantees, restrict the route to a manual queue.
4. Test one valid submission (one row and one internal notice), then one missing required field and one wrong field type (two visible exceptions and no successful effects). Submit the valid key again after success and from two workers at the same time. There must be no extra row or success notice.
5. Simulate interruption after a write may have committed. Record one alert to the owner. Inspect the destination by source ID and check the mailbox before allowing any replay. Run a separate revoked-connection test with one alert and no successful effects. Keep uncertain actions out of blind retries. Alerting must still work if the writer's grant has been withdrawn.
6. Pause the sandbox trigger, inspect running and queued jobs, save the boundary in the source log and switch back to manual intake. Reconcile by key; retain the test outcomes and the owner's read-back in the client workspace. The client decides whether and when to resume.
