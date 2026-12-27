# Online meetings

Open **Tools → Meeting notes → Online meetings** as the workspace owner.
Connect the [Recall.ai region and key](https://docs.recall.ai/reference/authentication)
that should pay for the visit. Sign-in verifies access with a filtered
[bot list](https://docs.recall.ai/reference/bot_list). The key goes into the connection vault.

Paste a Google Meet, Zoom or Microsoft Teams work link. Review the account, link,
passcode disclosure, recording terms and cost. Check that everyone has agreed
before requesting a [visible participant](https://docs.recall.ai/reference/bot_create).
Chausar asks for native [meeting captions](https://docs.recall.ai/docs/meeting-caption-transcription)
with [24-hour retention](https://docs.recall.ai/docs/storage-and-playback). It requests no video
file. [Automatic leave](https://docs.recall.ai/docs/automatic-leaving-behavior) limits recording
to an hour and each wait to five minutes. These limits do not quote or cap the bill.

- **Check status** reads the latest [provider state](https://docs.recall.ai/docs/bot-status-change-events).
  Admission and recording can be refused. Closing Chausar leaves the participant running.
- In the meeting, type a reply and approve the exact text for everyone. The
  [chat API](https://docs.recall.ai/docs/sending-chat-messages) requires chat to be enabled.
  Verify delivery in the room. An identical reply is sent at most once per visit.
- **Leave meeting** [requests departure](https://docs.recall.ai/reference/bot_leave_call_create).
  Check the status again. If uncertain, check Recall.ai or ask the host to remove the participant.
- **Review transcript** retrieves [speaker segments](https://docs.recall.ai/docs/download-schemas)
  only on request. A signed link never receives a Recall key. Save a text copy explicitly
  before captions expire. Local microphone recordings remain separate.

The most recent 100 visits come from workspace receipts. A receipt identifies a room by
a hash and stores the provider participant ID when confirmed. It omits the invite, passcode,
reply text, signed URLs and transcript. The same room requires a fresh review and a
confirmed end to its last visit. An uncertain request blocks repeats until checked in
Recall.ai and reconciled in Activity. No automatic join, response, model call or forwarding
is part of this flow.

The operation tests and browser tests use fictional credentials and a scripted loopback
server. Only debug builds support that origin. Normal account setup accepts a fixed Recall region.
