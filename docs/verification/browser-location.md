# Location sharing on a paired desktop

OB-browser-022 covers a shop asking where to show pickup points. The owner should see the exact site, understand that the site may keep a reading and be able to stop future readings.

## Run locally

The 29 December check used separately prepared CLI and UI builds. For a fresh run, use the [development prerequisites](../../README.md#run-a-separate-development-window) and Node 24. Run both blocks from the repository root. Chromium uses a local cache unless you supply an absolute `PLAYWRIGHT_BROWSERS_PATH`.

```sh
(
  set -eu
  cargo build --locked -p chausar-cli --target-dir target
  export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$PWD/ui/node_modules/.cache/ms-playwright}"
  cd ui
  npm ci
  npm run build
  node_modules/.bin/playwright install chromium
)
```

Run the unit and paired desktop checks with temporary homes.

```sh
(
  set -eu
  export CHAUSAR_BIN="$PWD/target/debug/chausar" CHAUSAR_UI="$PWD/ui/dist"
  export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$PWD/ui/node_modules/.cache/ms-playwright}"
  d=$(mktemp -d /tmp/chausar-check.XXXXXX)
  trap 'rm -rf "$d"' EXIT
  export HOME="$d/home" TMPDIR="$d/tmp" CHAUSAR_HOME="$d/app" CODEX_HOME="$d/codex"
  mkdir -p "$HOME" "$TMPDIR" "$CHAUSAR_HOME" "$CODEX_HOME"
  export CHAUSAR_KEY=file NO_PROXY=127.0.0.1,localhost
  unset CHAUSAR_LIVE_CODEX_HOME CHAUSAR_URL CHAUSAR_TEST_RELEASE CHAUSAR_TEST_ENGINE CHAUSAR_E2E_PORT
  cd ui
  node_modules/.bin/vitest run tests/unit/browser-location.test.ts --no-cache
  CHAUSAR_LOCATION_EXPIRY=1 node_modules/.bin/playwright test browser-location.spec.ts \
    --workers=2 --output="$d/results"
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
