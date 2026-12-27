#!/usr/bin/env bash
# Everything that needs Chausar's own signed-in Codex, in one go, once the owner has signed in on
# the Codex card. Run from the repository:
#
#   scripts/signed-in.sh [<Chausar's home>]
#
# The home defaults to $CHAUSAR_HOME, else ~/Library/Application Support/Chausar. It runs:
#   1. the live suites (crates/providers, crates/agents, crates/plans) against
#      <home>/programs/codex/home. The last one is three whole talks with invented people who want to
#      earn more; they are written to docs/verification/plans/people/ for a critic who did not build it;
#   2. the plan limits as Chausar reads them, to put beside Codex's own /status;
#   3. a look at ~/.codex by modification times only: which files changed while this ran. Nothing in
#      it is opened or read. Quit the owner's own Codex app first, or its own writes show up too.
# Each test deletes the conversations it made. Prompts are harmless, the model the smallest, at low
# effort. It costs a little of the plan's allowance, most of it for the three talks.
set -euo pipefail
cd "$(dirname "$0")/.."

home="${1:-${CHAUSAR_HOME:-$HOME/Library/Application Support/Chausar}}"
codex="$home/programs/codex/home"
if [[ ! -d "$codex" ]]; then
  echo "No Codex folder at $codex. Sign in on the Codex card in Chausar first." >&2
  exit 1
fi
if [[ "$(cd "$codex" && pwd -P)" == "$(cd "$HOME/.codex" 2>/dev/null && pwd -P || echo none)" ]]; then
  echo "That is the owner's own ~/.codex. Name Chausar's home instead." >&2
  exit 1
fi
export CHAUSAR_LIVE_CODEX_HOME="$codex"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target-signed-in}"

# Only a time is kept: a file whose own time is now. ~/.codex is compared with it at the end.
mark="$(mktemp -t chausar-signed-in)"
trap 'rm -f "$mark"' EXIT
sleep 1

failed=0
run() {
  echo
  echo "== $*"
  "$@" || failed=1
}
run cargo test -p chausar-providers --features live --test codex_live -- --ignored --nocapture --test-threads=1
run cargo test -p chausar-agents --features live --test codex_live -- --ignored --nocapture --test-threads=1
CHAUSAR_PEOPLE="$PWD/docs/verification/plans/people" \
  run cargo test -p chausar-plans --features live --test people_live -- --ignored --nocapture --test-threads=1

echo
echo "== The plan's limits (compare with /status in the owner's Codex)"
cargo test -q -p chausar-providers --features live --test codex_live -- --ignored --nocapture plan_limits 2>&1 \
  | grep '^limit:' || { echo "No limits were read."; failed=1; }

echo
echo "== ~/.codex, by modification times only"
if [[ -d "$HOME/.codex" ]]; then
  changed="$(find "$HOME/.codex" -newer "$mark" 2>/dev/null | sed "s|^$HOME/||")"
  if [[ -z "$changed" ]]; then
    echo "Nothing in ~/.codex changed while this ran."
  else
    echo "Changed while this ran (names only; the owner's own Codex app may account for some):"
    echo "$changed" | head -40
    failed=1
  fi
else
  echo "There is no ~/.codex."
fi

echo
if [[ $failed == 0 ]]; then echo "All passed."; else echo "Something above failed or needs a look."; fi
exit $failed
