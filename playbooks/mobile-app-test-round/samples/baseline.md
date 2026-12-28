# Bracken Notes RC functional QA report

Revision BASE-6 · scope BRACKEN-SCOPE-01 (agreed 15 December 2026) · staging · Lantern Release Desk

## Agreed coverage

Agreed pairs: 7. Passed: 2. Failed: 3. Blocked: 1. Not run: 1.

A pair is one flow on one agreed device and build. Passed and failed are observed functional results. Blocked pairs stopped before a functional result could be observed. Not run means there is no run result for that pair.

- Android 2.4.0, build 410, artifact BR-AND-410
- iOS 2.4.0, build 307, artifact BR-IOS-307

## Pair results

- **A-start · Open the fixture workspace · Pixel 7 · Android 14 · physical · Passed**
  Expected: The example workspace opens and displays its seeded notebook.
  Build 410. Evidence: EV-01 (recording, 2026-12-15T03:01:00Z).
- **I-start · Open the fixture workspace · iPhone 13 · iOS 17.6 · physical · Passed**
  Expected: The example workspace opens and displays its seeded notebook.
  Build 307. Evidence: EV-02 (recording, 2026-12-15T03:02:00Z).
- **A-save · Save a fixture note · Pixel 7 · Android 14 · physical · Failed**
  Expected: The saved note is still listed after restarting the app.
  Build 410. Evidence: EV-03 (recording, 2026-12-15T03:03:00Z) with log LOG-03 / EV-04 (recording, 2026-12-15T03:04:00Z). Findings: QA-01.
- **I-save · Save a fixture note · iPhone 13 · iOS 17.6 · physical · Failed**
  Expected: The saved note is still listed after restarting the app.
  Build 307. Evidence: EV-05 (recording, 2026-12-15T03:05:00Z) / EV-06 (recording, 2026-12-15T03:06:00Z). Findings: QA-01.
- **A-share · Preview an export · Pixel 7 · Android 14 · physical · Failed**
  Expected: A preview opens for the selected notebook and returns to the notebook when dismissed.
  Build 410. Evidence: EV-07 (recording, 2026-12-15T03:07:00Z). Findings: QA-02.
- **I-permission · Decline the notification prompt · iPhone 13 · iOS 17.6 · physical · Blocked**
  Expected: Declining the prompt leaves the example workspace usable.
  Build 307. The staged fixture account already had a notification decision recorded.
- **A-offline · Open a cached note offline · Pixel 7 · Android 14 · physical · Not run**
  Expected: The seeded title and text are readable without a connection.
  Build 410. No observation was supplied for this agreed pair.

## Defect triage

Blocker stops a release-critical journey. Major loses a core function. Minor has a usable workaround. Cosmetic is limited to appearance. These labels describe observed impact. Release priority remains with your team.

### QA-01 · Major · Saved note disappears after restart

Impact: The tester could not reopen the saved example note after restarting.

Affected pairs: A-save (reproduced in 2 runs), I-save (reproduced in 2 runs)

Steps:

1. Open the seeded notebook and create a note.
2. Save and confirm the note appears in the list.
3. Restart the app and reopen the notebook.

Actual: The note was absent from the notebook after restart.

### QA-02 · Minor · Export preview opens blank

Impact: The tester could reopen the notebook and continue editing without exporting.

Affected pairs: A-share (observed once)

Steps:

1. Open the seeded notebook.
2. Choose the export preview.

Actual: The preview opened but showed no pages.


Evidence identifiers refer to copies reviewed for the private handover. Please keep the material within the agreed recipient and custody scope. Reply with this revision to acknowledge which report you received. If you want a fix checked, share the issue keys and replacement artifact references privately.
