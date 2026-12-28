# Bracken Notes RC targeted fix check

Revision FIX-15 · agreed fix scope BRACKEN-FIX-01 (agreed 17 December 2026) · Lantern Release Desk
Baseline revision: BASE-6.

Only the failed pairs listed below were eligible for this fix check. Previously passing, blocked and unrun baseline pairs are outside this follow-up. The baseline report remains the coverage record.

- Android 2.4.1, build 411, artifact BR-AND-411
- iOS 2.4.1, build 308, artifact BR-IOS-308

Findings verified: 1. Findings still open: 1.

A verified finding needs two comparable baseline failure observations on each affected pair and two fresh passing observations on each of those same pairs. A remaining failure, blocked or omitted pair, or insufficient repeats leaves the finding open.

## QA-01 · Verified on replacement build · Saved note disappears after restart

- A-save · Pixel 7 · Android 14 · physical: Pass with repeat evidence. Evidence: EV-F01 (recording, 2026-12-17T03:01:00Z) / EV-F02 (recording, 2026-12-17T03:02:00Z).
- I-save · iPhone 13 · iOS 17.6 · physical: Pass with repeat evidence. Evidence: EV-F03 (recording, 2026-12-17T03:03:00Z) / EV-F04 (recording, 2026-12-17T03:04:00Z).

## QA-02 · Not verified · Export preview opens blank

- A-share · Pixel 7 · Android 14 · physical: Not checked. This failed pair was outside the agreed fix batch.

Evidence identifiers refer to reviewed private copies. This check applies to the listed replacement builds and devices. Please contact us through the agreed private route if an open finding needs a new scope.
