# Podcast articles and show notes

The editorial desk turns a producer-cleared English transcript into a private release package. The producer receives an article, five pull quotes, timestamped show notes, title and description, a newsletter blurb, and a source index to keep for review. The invoice follows the producer’s written acceptance.

## Set up the desk

Preview the package and set your studio name, editor, mailbox, per-episode fee and accountant-approved tax and payment terms. Activate the workflows and only the routines you want to use. Both writing agents require an available model. Run the fictional example before adding client material.

For a producer who expects an introduction, add a Podcast introduction with the invitation and an observed gap for a specific episode. Run **Find invited podcast introductions** or use its weekly routine. Review the proposed email in Outreach. When a producer asks for a quote, move the account to Quoted and run **Offer one episode**. Record their written agreement, approver and brief before moving the account to Active. The same producer mailbox is tracked once by the introduction routine. An owner handling several shows for that producer can register those relationships directly.

## Prepare an episode

1. Create one Podcast editorial job per show and stable episode identifier. Link the billing organisation. Begin with package edition 1. Keep the source reference and revision distinct from the edition number.
2. Record the publisher’s written permission to reuse the episode, including the host and guest terms. Enter the English transcript, confirmed duration in whole seconds, the approved speaker roster as a JSON array of names, and the approved editorial scope and sponsorship disposition. If a specialist must review claims, choose Specialist review and leave the episode on hold until the producer clears a suitable scope. Enter the producer-approved text when the package needs a disclosure.
3. Enter the transcript as a JSON array in playback order. Use unique segment IDs, nonoverlapping ranges and a verified speaker name on every editorial row. Use integer seconds from the start of the recording. Mark ads, unclear speech and restricted material with their time ranges and no names or text. The intake accepts up to 90 minutes, 160 rows and 38,000 characters. Use the original source privately to fill gaps or verify timings.

```json
[
  {"id":"open","start":0,"end":33,"speaker":"Dev Rowan","kind":"editorial","text":"Our guest runs a community repair bench."},
  {"id":"break","start":33,"end":50,"kind":"ad"},
  {"id":"offrecord","start":50,"end":62,"kind":"restricted"}
]
```

4. Run **Prepare one podcast episode** with the job ID. Check any hold in the episode record. A machine can confirm a literal match in a transcript. The editor listens to the source and checks selection, meaning and factual framing. Review the exact copy and private source index before preparing the handoff. Outreach separately asks you to approve the finished email.
5. Use **Record a producer decision** after the handoff has been sent. Copy a reference to the producer’s written reply confirming the exact edition. To record the included correction, give its reply reference and the consolidated instructions, then run preparation again. For a change to the transcript, update its source revision before rerunning. Track successive drafts and decisions in the job history and sent correspondence.
6. Run **Prepare invoices for accepted podcast episodes** for the concluded month, or use its scheduled run. Confirm the episode, customer and tax on the draft. After issue, review the cover note and PDF in Outreach.

## Recover from a hold

Keep a transcript revision fixed once reviewed. For a dispute or a source change after preparation, stop the unsent sequence, update the revision or use **Withdraw a podcast episode**, and review the latest copy again with the producer. If an old edition already left, tell the producer which passages to hold or remove before they publish. If clearance is withdrawn after acceptance, handle removal and any billing change directly with the producer. A new delivery after a disputed or withdrawn edition needs the owner to check the prior receipt and arrange the replacement.

A tool failure can leave a saved edition without a queued or recorded handoff. Inspect the workflow and Outreach before doing anything again. If there is a matching receipt for that edition, recover its ID on the job. If nothing left and a valid handoff cannot be recovered, use the checked copy on the record for a private owner-led delivery and handle its acceptance and invoice manually. Resolve bounced or uncertain messages in Outreach before considering any resend. Never accept a package or issue an invoice whose delivery is uncertain.

Transcription, listening to the original audio, clearing rights, specialist review, disclosure and link checks, publishing, analytics and removal of retained files are owner or producer work. Agree the retention period and review who can access the files and record history before taking in a client transcript.
