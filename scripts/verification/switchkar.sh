#!/bin/sh
# Run the six groups of Switchkar regression tests with a debug engine and a
# built interface. The fixtures supply the clock, provider and local mailboxes.
set -eu
cd "$(dirname "$0")/../.."
: "${CHAUSAR_BIN:=$PWD/target/debug/chausar}"
: "${CHAUSAR_UI:=$PWD/ui/dist}"
if [ ! -x "$CHAUSAR_BIN" ] || [ ! -f "$CHAUSAR_UI/index.html" ] || [ ! -x ui/node_modules/.bin/playwright ]; then
  echo "Build the debug engine and UI first. Set CHAUSAR_BIN and CHAUSAR_UI to their paths." >&2
  exit 2
fi
case "$CHAUSAR_BIN" in /*) ;; *) CHAUSAR_BIN="$PWD/$CHAUSAR_BIN" ;; esac
case "$CHAUSAR_UI" in /*) ;; *) CHAUSAR_UI="$PWD/$CHAUSAR_UI" ;; esac
export CHAUSAR_BIN CHAUSAR_UI
unset CHAUSAR_LIVE_CODEX_HOME CHAUSAR_URL CHAUSAR_TEST_RELEASE CHAUSAR_TEST_ENGINE
dir=$(mktemp -d /tmp/chausar-check.XXXXXX)
trap 'rm -rf "$dir"' EXIT
trap 'exit 1' INT TERM
export TMPDIR="$dir" CHAUSAR_HOME="$dir/profile" CODEX_HOME="$dir/codex" CHAUSAR_KEY=file
mkdir -p "$CHAUSAR_HOME" "$CODEX_HOME"
status=0
for id in 01 11 41 51; do
  echo "Checking Switchkar cases starting at AC-0$id"
  python3 -IBu "scripts/verification/switchkar_$id.py" || status=1
done
# The UI cases cover the remaining groups and the sign-up controls. Never
# share an engine or output directory with the owner's app.
(
  cd ui
  node_modules/.bin/playwright test tests/e2e/switchkar-*.spec.ts \
    --workers=1 --trace off --output="$dir/results"
) || status=1
exit "$status"
