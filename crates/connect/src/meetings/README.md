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

## Recovering a missing participant ID

If the join response was lost, open **Recent online meetings** and select the unconfirmed
visit. In the original Recall.ai account, check the room and request time. Copy that visit’s
bot ID into **Recall.ai bot ID** and choose **Verify and link participant**. This also works
after marking the request done in Activity. **Check status** shows whether the participant
entered the room. If you cannot identify the visit, check with the host or Recall.ai. Only
mark a request not done in Activity if you have verified that it did not happen.

The owner-only `meetings.reconcile` operation reads that one bot. It cannot create a bot,
request departure or submit a reply. New requests carry a random visit reference in Recall
metadata. Recovery matches that reference, the room, the bot ID and the original connection,
endpoint and credential binding. Before saving, it checks that the receipt, attempt and
account still match and that another visit has not claimed the bot. It settles an uncertain
receipt and saves the ID in one transaction. A missing or mismatched answer leaves it alone.

Older requests have no visit reference. For those, Recall must report the original bot
name and a creation time within one minute of the request for the ID the owner supplied.
A retried request, a later credential replacement or insufficient evidence blocks recovery.

## Another visit to the same room

Use **Check status** before disconnecting the old account. A leave acknowledgement,
waiting room or unknown status keeps the room blocked. A verified terminal phase stays
on the join receipt across restarts and account removal. The next **Review meeting** is
local and requires that evidence. Review the new link and account, confirm consent and
approve charges again. Concurrent requests for that visit share the same receipt key.

The most recent 100 visits come from workspace receipts. The receipt retains a room hash,
account binding, visit reference, confirmed participant ID and verified end where available.
It omits the invite, passcode, key, reply text, signed URLs and transcript. There is no
automatic join, response, model call or forwarding.

The operation tests and browser tests use fictional credentials and a scripted loopback
server. Only debug builds support that origin. Normal account setup accepts a fixed Recall region.
