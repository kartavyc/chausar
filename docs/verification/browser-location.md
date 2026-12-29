# Location sharing on a paired desktop

OB-browser-022 covers a shop asking where to show pickup points. The owner should see the exact site, understand that the site may keep a reading and be able to stop future readings.

## Run locally

Use the prepared CLI and static UI from the same build lane. The 29 December check used `bin108/chausar` and `ui114` under `target-parity-local/dec29/next`. Run from `ui/` with the existing Node dependencies and Playwright Chromium cache. Set `build` to the absolute path of that directory if it is outside the checkout.

```sh
(
  set -eu
  build=${build:-"$PWD/../target-parity-local/dec29/next"}
  d=$(mktemp -d /tmp/location.XXXXXX)
  trap 'rm -rf "$d"' EXIT
  mkdir "$d"/tmp "$d"/home "$d"/codex
  export TMPDIR="$d/tmp" CHAUSAR_HOME="$d/home" CODEX_HOME="$d/codex"
  unset CHAUSAR_LIVE_CODEX_HOME CHAUSAR_E2E_PORT
  export CHAUSAR_BIN="$build/bin108/chausar" CHAUSAR_UI="$build/ui114" CHAUSAR_KEY=file
  node_modules/.bin/vitest run tests/unit/browser-location.test.ts --no-cache
  CHAUSAR_LOCATION_EXPIRY=1 node_modules/.bin/playwright test browser-location.spec.ts \
    --workers=2 --output "$d/results"
)
```

Omit `CHAUSAR_LOCATION_EXPIRY=1` for five quick scenarios. The two additional checks use elapsed time on the running engine. Allow about six minutes with two workers.

## What the checks establish

- A disposable desktop pairs through the local server. In English and Hindi, the owner can share once, authorize fresh readings for one tab, stop while a reading is pending and decline the outstanding request. The shop receives the browser's denial code. An ownerless tab has no agent-wide consent.
- A paired member cannot inspect or answer the request. A second paired owner cannot reuse the first device's grant. A permission change on the simulated sensor stops reuse. The server rejects a missing position.
- A new port is a different origin. Neither the old request nor a delayed reading can answer the new page. The site can set a shorter timeout. The optional clock checks exercise the default one-minute timeout and rejection of a five-minute grant after expiry.
- A local stand-in directs a fictional agent to open three real tabs. With explicit consent in Hindi, a second tab on the same site gets a different reading when viewed. A different port still asks. A mismatched agent ID cannot reuse the grant. Stopping sharing on the second tab clears the first tab's grant too.

The test replaces geolocation and its permission state in a fresh Playwright page before the UI loads. The loopback shop checks for Chausar's installed bridge before requesting a reading. The engine uses the Playwright browser with a disposable profile. Never enable native location for this check.

## Boundaries

This exercises the served desktop UI and paired loopback transport. Physical sensors, macOS permission prompts, the packaged Tauri webview and remote TLS connections remain unverified. The bridge serves secure, permitted top-level documents only. A watch receives one fix. A concurrent request gets position unavailable. Background tracking and permanent consent are outside this flow. Revocation prevents future reuse and cannot erase a reading the site already received.
