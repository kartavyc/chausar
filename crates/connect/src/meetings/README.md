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

## Public chat mentions during a Google Meet visit

After **Review meeting**, choose **Use real-time captions for this visit**. This requires
the signed Recall streaming endpoint to be configured. For Google Meet, choose **Show public
@Chausar mentions from Google Meet chat** and check the new review. Get everyone’s permission
for chat separately. The participant can receive other messages too. Recall forwards all
readable chat to the endpoint, where Chausar discards private and unaddressed messages.
Calendar visits and existing caption approvals never opt in.

After admission, use **Check status** and open **Show real-time captions**. Leave the live
view open so it can refresh admission. Ask participants to use a separate **@Chausar** or
**@चौसर** in a public plain-text message. Look for **Public chat** with the sender and time.
**Review a private answer** shows just the selected message and name for the usual AI review.
Check the reply separately before sending it to everyone. If the message expires, read the
original in Meet and write a fresh reply. **Stop and discard live captions and chat mentions**
stops local intake for this visit. Use **Leave meeting** to ask Recall to stop processing.

The [Recall chat webhook](https://docs.recall.ai/docs/receiving-chat-messages) uses
`participant_events.chat_message` and the same signed callback as captions. A manual
`meetings.review` with `live_captions` and `chat_mentions` requires `everyone_agreed_chat`
on join as well as the audio and cost confirmations. The engine checks the signed bot ID,
visit metadata, original account, workspace and active consent. Only
[public recipients](https://docs.recall.ai/docs/download-schemas) qualify. A confirmed
in-call check opens intake for one minute. Further checks refresh it. Each line expires
within one minute of its signed time, even when retried. A line marked `chat` carries an
opaque `ask` reference for this visit. The live view, AI review and unedited answer approval
all depend on that source remaining available. No chat goes into a stored transcript,
private excerpts or summary. This flow has been exercised with fictional loopback services only.

## Drafts from the captions

Both drafts are optional, owner only, and use the usual AI from **Settings, AI**. It must be a
model API: a program with its own tools or sessions is refused. **Review AI and cost** names it
and shows the meeting words it would receive. Each yes pays for one request with exactly those
words, that visit, account, model and thinking level. A second click, a repeated request, a failure
or any change needs a new review. Tokens and any reported cost go to AI usage, and a failed request
is counted with unknown figures.

- **Answer a participant.** While Chausar is in the call, choose a caption line that says
  “Chausar” or “चौसर”, or paste a question. The model gets that line with up to six before and
  three after from the same recording, or only the pasted text. **Put in reply box** copies the
  draft. The reply above still needs approval of the exact text.
- **Summary draft.** After Chausar has left, review the transcript and ask for a summary. It reads
  up to 48 KB of captions and says when that is not all. **Add to private notes** appends it below
  what is there. Nothing is saved until **Save private notes**. A failure changes neither.

The model call is `agents.temporary_draft`, which keeps no run or prompt. A review is a random
reference to a hash in memory, removed when a draft first uses it. The words are not held: the draft
reads the captions again and is refused if they differ. A restart forgets every open review.
`meetings.draft_answer` and `meetings.summarize` fetch the captions themselves, so a line from one
visit cannot be used in another. The meeting and AI are checked again after the model answers.
Captions go to the model inside outside-text marks, without tools, saved notes or chat.

Limits:

- A change to the fetched transcript needs a new review. An answer sends only the selected
  question and nearby lines, and a pasted question sends only the pasted text.
- Spoken questions appear only once Recall offers a caption download. That this happens while a
  call is still running is not verified against the live service. If it does not, paste the
  question.
- For a regular caption visit, paste a chat message into the private answer form.
- Captions can misspell the name. A line is found only when it is spelled as above.
- The model knows nothing about the business, so check or replace its facts.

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
It omits the invite, passcode, key, reply text, signed URLs, transcript and drafts.

## Calendar attendance

In **Calendar → Meeting attendance**, refresh Google or Outlook and set a calendar
choice. A calendar event’s **Attendance** control lets you choose for that occurrence
or for its series. An exact choice takes priority over a series choice, then the
calendar default. Use **Skip** at any level to override a broader selection. Choosing
**Skip** for an occurrence withdraws any outstanding approval for that occurrence.

Every automatic visit needs a separate review and approval from the owner. The review
shows the exact link, time, guests and paying account. Confirm that you gave everyone
recording notice, everyone agreed, and you approve the invitation and charges. A visit
uses the existing visible participant and caption settings. Admission and recording
permissions stay with the meeting platform.

Chausar checks the original accepted invitation when the meeting starts. An edit,
cancellation, missing event or change to the winning rule or paying account requires a
fresh review. If Chausar misses the start by two minutes, it records the missed visit.
Recent attendance decisions appear in Calendar, and participant status and recovery
are in **Recent online meetings**. The join receipt deduplicates an occurrence across
restarts and copies of the same room and start time. An unconfirmed request is never
retried automatically. Rules and approvals stay on this engine.

The operation tests and browser tests use fictional credentials and a scripted loopback
server. Only debug builds support that origin. Normal account setup accepts a fixed Recall region.
