# Indian-language subtitles and dubbing

This desk localizes an authorized locked video cut into reviewed subtitles or a separately recorded human narration mix. It checks cue timing, writes private SRT and WebVTT files, and ties owner approval and delivery evidence to the exact staged revision.

## Set up the desk

1. Preview the playbook and enter your two rates, tax and invoice terms, billing address, agreed screening limits and the desk name. Confirm subtitle limits in the target player and mix limits with the client. The initial limits are desk defaults.
2. Activate the production workflow. Activate the enquiry routine only if you want permissioned responses drafted in Outreach from the desk’s connected mailbox. Enter each incoming request or consented editor introduction once, with the exact reply address and permission reference. The routine reads five eligible enquiries at a time. Review the recipient and words in Outreach before approving them.
3. Create one locked cut per quote batch. Record the private master reference, measured runtime, source locale, allowed target locales and uses, delivery date, written clearance and accepted order. Identify the approver and secure handoff destination. Have the owner move the source to **Cleared** after comparing the recorded scope with the written rights.
4. Set up a private working area for the owners, language reviewers and recording studio. Keep masters, contracts, cast details, local transcript tools and account credentials within the routes the parties approved. In Chausar, record evidence references and only those cue excerpts that the work requires.

## Enter cues and review evidence

Create a localized track record for each ordered locale, output and revision. Use `srt`, `vtt` or `dub`. Record the script and register, whether the revision fulfills one chargeable order line, and the native review reference and revision. Use new revisions for changes after staging. For a recut, a changed rights scope or a new rollout quote, open a new source batch. Finish receipt recording before closing the batch.

Source cue rows use stable increasing integer IDs, millisecond in/out points and the approved literal terms shared across locale tracks. Target cues use the same IDs and include plain UTF-8 text, with a newline for a subtitle line break. Keep translated spellings and localized numeral equivalents in the locale brief for the native reviewer. Each cue table accepts up to 500 rows, with a locked cut of at most 120 minutes. Scope longer programmes as separately quoted, approved cuts.

```json
{
  "source_cues": [{"id": 1, "start_ms": 0, "end_ms": 3300, "terms": ["Neem"]}],
  "target_cues": [{"id": 1, "start_ms": 200, "end_ms": 3400, "text": "Neem की ट्रे रखें।"}],
  "back_checks": [{"id": 1, "meaning": "Set down the Neem tray."}]
}
```

Reviewers compare every cue against the source and glossary, verify names, numerals, register and meaning, then sign for that exact revision. Record the number of distinct cues they corrected. Give three different back translations, or one per cue if there are fewer than three. For specialized claims, the owner records the qualified subject reviewer’s evidence as well.

For a dubbing track, verify written human narrator permission before the session. Record `voice_permission` with `status` (`granted` or `withdrawn`), `method` (`human`), `cut`, `locale`, `scope` (the exact approved distribution scope on the source), `narrator`, `ref` and `until` (ISO date). The studio privately records and mixes the WAV, then listens to picture and supplies `audio_qc` with `revision`, `name`, `sha256`, `duration_ms`, `peak_dbfs`, `lufs`, `clipped_samples` and `listen_ref`. Use a filename ending in `.wav` with ASCII letters, digits, hyphens or underscores before the extension. Enter the measurements and fingerprint of the WAV reviewed by the studio.

## Stage, approve and reconcile

1. Run **Process language track** with `stage` and the track record ID. It checks scope, review signatures, cue coverage, overlap, runtime, drift, plain text, protected terms, and the agreed line and speed limits for subtitles. Reading speed counts NFC Unicode code points and excludes line breaks. Dub checks compare track and consent details and evaluate measured audio evidence. A successful run saves the timed text in workspace Files under `language-tracks/<source-id>/` and returns the private preview note. For dubbing, this WebVTT file serves as a spotting guide.
2. Check playback against the exact master and agreed player. Use the approved route to share the private preview. Obtain written permission for the exact language, revision, file fingerprints and recipient.
3. Run **Process language track** with `authorize`, the written approval reference, the timed text SHA-256 and the WAV SHA-256 for a dub. Confirm the displayed files and destination at the owner step. Recheck scope and filenames immediately before the manual secure transfer.
4. When the named recipient confirms the exact files or the transfer supplies an accepted receipt, run **Process language track** with `receipt`, the actual acknowledgment reference and date and those same fingerprints. Review the resulting delivery manifest. If delivery is uncertain, check with the recipient before repeating the transfer.
5. Reconcile the ordered outputs against the receipts, with a single chargeable revision per locale and format. Record the reconciliation reference and close the cut. Run **Draft earned localization fees** for the completed month containing reconciliation. Compare both Money drafts and quoted quantities before issue. Keep the scope and receipt evidence for the agreed term and handle source cleanup through the appropriate private tools.

Source clearance, transcription, translation, linguistic decisions, narration, measurement of the actual WAV, destination playback, file transfer and invoicing approval are human work. The sandbox exercises typed dub evidence using a fictional WAV fingerprint and checks the actual emitted SRT and WebVTT bytes. Use the localization team in the approved workspace for transcript drafting and cue questions as needed. The playbook’s source research is the December brief in the internal Chausar checkout under `docs/research/businesses/indian-language-subtitles-and-dubbing.md`. Market references and accountant decisions need review before use.
