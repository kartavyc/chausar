# Indian-language subtitles and dubbing verification

The prebuilt round-b CLI returned `pass` on `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/indian-language-subtitles-and-dubbing`. The check used isolated Chausar and Codex homes, file keys and an unset live Codex home. It ran 76 successful assertions across three scenarios with zero errors, warnings or blocked checks.

| Scenario | Assertions | Evidence |
| --- | ---: | --- |
| Locked cut | 49 | One permissioned enquiry response in the stand-in mailbox, actual Hindi SRT and Tamil WebVTT, approved fingerprints, two receipt dates, 33.3 corrected cues per 100 and two one-time Money drafts. |
| Incomplete or unsafe | 14 | An impersonation request was disqualified. An unsupported locale, stale review, missing narrator permission, cue overlap, excessive reading load and audio overrun were refused. A separate Hindi WebVTT fixture passed. |
| Stale approval | 13 | Duplicate stage requests preserve the original bytes. A wrong fingerprint, withdrawn narrator consent, changed destination and source hold each prevented progress. |

The Hindi SRT fingerprint was `0682dabac29653280c1678c3311dd9739a76ce6dfe6b485b43effd95849eec67`. The Tamil spotting guide WebVTT fingerprint was `b48994d8d8cbbb7d1b4e94fa82625de339c3d68733f9e2bce0f2bb5bbefd1484`. An independent calculation using the fixture cues, UTF-8, NFC and each format’s timestamp separator agreed with the engine’s file fingerprints. The fixture WAV digest and studio report are invented evidence. The check generated timed text only.

Each accepted fixture track represents one started source minute for a 14-second cut. The December Money drafts were 32,000 and 72,000 INR minor units respectively. A repeated billing run left two drafts. The normal story recorded the Hindi receipt on 17 December and the Tamil receipt on 18 December against a 17 December due date.

## Client documents reviewed

One reply went to a stand-in address. The intake, preview, receipt and billing notes below were rendered locally. Test choices represented the owner, and no audio, media transfer, live account or outgoing network request was used.

### First response

Stand-in recipient `producer@fable-sprout.example` from `con_locale_desk` on 2026-12-16 15:40. The owner test approval released the exact response.

**Subtitles and dubbing for Fable Sprout Learning**

> Hello Fable Sprout Learning team,
>
> I’m following up on the localization enquiry you asked us to respond to. We prepare timed subtitles and reviewed narration for producers working with Indian languages.
>
> Which clip and languages should we start with? A rough runtime, the planned release date and the player you use are enough for a first conversation. We can then agree a short passage to review for wording, timing and script before we scope the full cut. Please keep any private master or contract in your own storage until we agree a transfer route.
>
> Regards,
>
> Lantern Locale Desk
>
> If you would rather close the enquiry, reply “stop”.

### Source and language intake

**What we need for Monsoon seed trays**

> Please confirm that cut-02 is the locked cut of Monsoon seed trays and identify the exact master version in the private folder we agreed to use. Please give us the written authority to adapt and distribute this cut with its included material, specifying the languages, destinations, territories and end of permission.
>
> For each language, tell us the script, register, spellings and terms to leave intact. Include any existing transcript, timecodes and player requirements. Tell us who can review wording in that language, approve the preview and accept the final files.
>
> If you ordered a narrated mix, please confirm your playback specifications. We will need a named narrator and written permission that covers the recording and the planned use before a session is booked.
>
> Please confirm the release date, the ordered files and the approved handoff route in the same scope note. If the picture changes, send the new cut label so we can check how the change affects the schedule and work.

### Hindi subtitle preview

**Preview of Seed tray Hindi subtitles r1**

> Please review the hi-IN version of Monsoon seed trays against cut-02 in your agreed preview player.
>
> - Timed text file: hi-IN-srt-r1.srt
> - Revision: r1
> - Timed text fingerprint (SHA-256): 0682dabac29653280c1678c3311dd9739a76ce6dfe6b485b43effd95849eec67
> Reviewed cues: 3
>
> The native reviewer checked meaning and timing against the locked cut. Their back-translation samples:
>
> - Cue 1: Set down the Neem tray.
> - Cue 2: Put two seeds in each cell.
> - Cue 3: Keep the tray in shade.
>
> Please load the subtitle file against the locked picture and check script display, wording and cue timing.
>
> To request a correction, point us to the cue number or playback time and the wording you want reviewed. When the version is ready, reply with written approval of the listed files for the agreed destination.

### Tamil narration preview

**Preview of Seed tray Tamil narration r1**

> Please review the ta-IN version of Monsoon seed trays against cut-02 in your agreed preview player.
>
> - Timed text file: ta-IN-dub-r1.vtt
> - Revision: r1
> - Timed text fingerprint (SHA-256): b48994d8d8cbbb7d1b4e94fa82625de339c3d68733f9e2bce0f2bb5bbefd1484
> Reviewed cues: 3
>
> The native reviewer checked meaning and timing against the locked cut. Their back-translation samples:
>
> - Cue 1: Set down the Neem tray.
> - Cue 2: Put two seeds in each cell.
> - Cue 3: Keep the tray in shade.
>
> For this dubbed version, the timed text is the spotting guide. Please review seed-tray-ta-r1.wav (SHA-256 dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd) against picture.
>
> To request a correction, point us to the cue number or playback time and the wording you want reviewed. When the version is ready, reply with written approval of the listed files for the agreed destination.

### Hindi subtitle receipt

**Delivery record for Seed tray Hindi subtitles r1**

> # Localization delivery record
>
> - Programme: Monsoon seed trays
> - Locked cut: cut-02
> - Language: hi-IN
> - Track revision: r1
> - Reviewed cues: 3
> Confirmed receipt date: 17 December 2026
>
> Files
>
> - hi-IN-srt-r1.srt (SHA-256 0682dabac29653280c1678c3311dd9739a76ce6dfe6b485b43effd95849eec67)
>
> The names and fingerprints identify the reviewed versions associated with your delivery. For a question about wording or sync, please give the revision and cue number or playback time. If you plan to use the track with a different cut or on a different destination, please contact us to review that use first.

### Tamil narration receipt

**Delivery record for Seed tray Tamil narration r1**

> # Localization delivery record
>
> - Programme: Monsoon seed trays
> - Locked cut: cut-02
> - Language: ta-IN
> - Track revision: r1
> - Reviewed cues: 3
> Confirmed receipt date: 18 December 2026
>
> Files
>
> - ta-IN-dub-r1.vtt (SHA-256 b48994d8d8cbbb7d1b4e94fa82625de339c3d68733f9e2bce0f2bb5bbefd1484)
> - seed-tray-ta-r1.wav (SHA-256 dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd)
>
> The names and fingerprints identify the reviewed versions associated with your delivery. For a question about wording or sync, please give the revision and cue number or playback time. If you plan to use the track with a different cut or on a different destination, please contact us to review that use first.

### Invoice cover note

**Invoice for Monsoon seed trays cut-02**

> The issued invoice lists the approved localization work for Monsoon seed trays (cut-02). It uses the locked source runtime, rounded up to the next minute when there is a partial minute, for each chargeable delivered language track in the agreed scope.
>
> Please use the number, due date and payment details on the issued invoice. If a language track on it differs from the delivery you accepted, tell us the language and revision so we can check the line against your approval and receipt.

## Production limits and estimates

The owner checks written rights and release approval, maintains the qualified reviewer route, listens against picture, checks the actual WAV fingerprint and transfers the files. The recipient or approved transfer system supplies receipt evidence. The owner issues Money drafts and completes retention cleanup. The workflow compares the provided studio measurements and evidence references. Production player behavior, language review and WAV measurements were outside the synthetic test.

Runtime limits are 500 cues per track, up to 120 minutes per locked cut, and up to 100 delivered chargeable revisions in automated invoice reconciliation. Studio and linguistic estimates in the economics model use fictional fixture values. Replace them with timed transcription, revision and review records, and actual narrator and engineer quotes or invoices from pilot work.

The installation preview flags source and distribution rights, platform and voice disclosure requirements, tax treatment and competitor-rate confirmation for review. The implementation and synthetic checks took approximately 15 minutes. No engine blocker remained in the scoped strict check.
