# Long video to short clips

One producer supplies one original recording of up to 90 minutes. For each accepted pack, deliver one to six reviewed 1080 × 1920 MP4s, one SRT per clip and a review index with titles, posting copy and exact source cuts. The quote covers one consolidated correction. Each subsequent recording is a new pack.

## Set up and qualify the pilot

1. Preview the playbook with your studio name, pack fee and accountant-approved invoice terms. Activate it when ready. To use email, select a studio mailbox you control and review each prepared note before release. The private file route works independently of the mailbox.
2. File the producer’s invitation as an **Invited clip enquiry**. The routine prepares one introduction from those recorded enquiries. Run **Offer a recording clip pack** after the producer requests the scope and price.
3. Record the producer’s acceptance, destination, designated approver, caption language and glossary, layout brief and private transfer route on the **Clip customer**. Activate the customer. Link the **Source recording and clip batch** to the active brief and the Customer record used by Money.
4. Put the owner-supplied original in Files as `Clips/<batch-key>/source.mp4`. Use a unique lowercase key. Record the runtime and current SHA-256 from the Files entry, the cleared intake date, the agreed clip count and edition 1. Store written references for ownership and reuse, every speaker’s consent, speech-only audio, the agreed scope and fee, and any relevant claims or sponsor decision. If the dialogue arrives separately, align the original dialogue locally and secure clearance on the resulting source revision. Confirm retention with the producer at intake.
5. Mark clear windows and exclusions in source-relative milliseconds. Put notes only on clear windows and use non-sensitive factual descriptions. Clearance applies to the permitted footage, sound, guests and destination together. For a clinical or financial statement, have the speaker decide whether the passage can stand alone and record the decision. Keep any required qualifier in the cut and title. Put approved sponsor wording on the pack only when the producer has cleared it.

A window list uses this shape.

```json
[
  {
    "id": "sketch",
    "start_ms": 12000,
    "end_ms": 36000,
    "use": "clear",
    "note": "Keep the paper and both hands in view. The speaker limits the tip to the paper weight shown."
  },
  {
    "id": "guest-exclusion",
    "start_ms": 92000,
    "end_ms": 98000,
    "use": "exclude"
  }
]
```

## Select, edit and review

1. Run **Shortlist cleared moments** with the batch record ID as `batch_id`. The workflow checks rights, source hash and exclusions before the moment editor sees the eligible notes. Use a model approved for those notes. Review the shortlist in the original footage, including speech and visuals on both sides of each cut. Stop if the suggested excerpt loses context. Change the notes and rerun selection if necessary.
2. Edit the selected continuous ranges locally. Use Chausar’s video tools with local FFmpeg available, or an existing local editor. Use a fitted or split view if a tight crop would lose a slide, speaker or important object. Align and verify original dialogue. A fluent reviewer corrects names, Hindi and English wording, cue timing and where the captions fall in the vertical frame. Use those same cues for burned-in captions and the supplied SRT. Check the destination’s current safe area, file limits and disclosure requirements.
3. Check the export in playback and with local inspection. Use the measured display dimensions, final duration within 100 ms of the cut, integrated loudness from −16 to −12 LUFS and at most 1.5 seconds of leading or trailing silence. The operator compares the rendered captions and framing with the source and the planned cue text. Upload the export as `Clips/<batch-key>/v<edition>/clip-<window-id>.mp4` and record its current SHA-256. Write the reviewer, framing and caption notes with each export in the batch’s edit list. Record a shortfall reason if fewer clips passed than the quote target.

Example edit fields for two caption cues from the fictional fixture below. Supply the full reviewed cues for a real clip.

```json
{
  "id": "sketch",
  "in_ms": 13000,
  "out_ms": 35000,
  "measured_ms": 22000,
  "width": 1080,
  "height": 1920,
  "lufs": -14,
  "head_ms": 300,
  "tail_ms": 400,
  "framing": "fit",
  "picture_check": "Both hands and the grain marks are visible.",
  "caption_check": "Checked the producer glossary and cue timing.",
  "reviewer": "Benita Vale",
  "title": "Find the grain before you fold",
  "posting_copy": "Benita marks the grain direction for this paper weight before folding.",
  "file_sha256": "<current hash reported by Files>",
  "cues": [
    {"start_ms": 400, "end_ms": 2000, "lines": ["Pehle grain ka nishaan lagao."]},
    {"start_ms": 2200, "end_ms": 4800, "lines": ["Use this guide for this paper weight."]}
  ]
}
```

## Hand over the exact edition

1. Run **Prepare a reviewed clip edition** for the batch. Use `mail: true` if you want a separate email pending approval. Compare the complete MP4s and cue text with the evidence before approving. The workflow verifies source and export digests, builds the SRTs and index, and records the precise version and SHA-256 of each deliverable in the inventory. The index email attaches the text index. Copy only the pinned MP4, SRT and index versions into the agreed private transfer. When reading a recorded Files revision directly, use `files.read` with its `id` and `version`. Confirm that the bytes match the recorded digest and that the current clearance still permits transfer. Keep the original footage, rights papers and internal inventory private.
2. Ask the named producer for one written decision that names the edition and every clip ID. Run **Record the producer’s clip decision** with the batch ID and a `feedback` object containing `edition`, `producer`, `clip_ids`, `transfer` and `reference`. Use `changes` for consolidated corrections, with clip-relative timestamps. Use `quoted_fee_confirmed: true` for acceptance only after the producer confirms the delivered scope and quoted fee in writing. Handle a newly negotiated fee in Money with the producer before issuing an invoice.
3. For a correction, inspect the saved prior inventory and change request. Export revised MP4s to the edition 2 folder, populate its edit list, and run review again. Keep a further change request pending until you agree a separate order. Use **Withdraw a clip batch** if rights change, then close access to transferred files and ask the producer to recall any affected copies. Follow the agreed retention for the source, edit caches and file revisions.
4. At the start of the following month the billing routine drafts one fee per accepted pack. Match it to the signed-off scope, fee and customer, then issue it from Money. Use the producer’s own usage data in a later review to decide which future recordings merit another pack.

The workflows handle selection, bounds, version checks, captions and pack indexing, approval records, and billing drafts. The studio handles local transcription, cutting, reframing, loudness measurement, playback and language sign-off, private media transfer and storage cleanup. The producer handles publishing and shares analytics at their discretion.

[Full fictional correspondence](../../docs/verification/playbooks/long-video-to-short-clips/the-story.md) · [Second edition sample](samples/paper-bench.md)
