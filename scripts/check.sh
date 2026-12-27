#!/bin/sh
# Every gate a change must pass, in the order CI runs them. Stops at the first failure.
#   scripts/check.sh          everything
#   SKIP="ui deny" scripts/check.sh   leave some out (names: fmt clippy test contracts machines ui licences deny)
set -eu
cd "$(dirname "$0")/.."
export PATH="$PWD/tools-local/bin:$PATH"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/target}
skip() { case " ${SKIP:-} " in *" $1 "*) echo "-- skipped $1"; return 0;; esac; return 1; }
step() { printf '\n== %s\n' "$1"; }

skip fmt || { step "format"; cargo fmt --all --check; }
skip clippy || { step "clippy"; cargo clippy --workspace --all-targets --locked -- -D warnings; }
skip test || { step "tests"; cargo test --workspace --locked; }
skip contracts || {
  step "contracts up to date"
  tmp=$(mktemp); cargo run -q --locked -p chausar-cli -- contracts "$tmp"
  diff -u ui/src/contracts.ts "$tmp" || { echo "ui/src/contracts.ts is stale: run scripts/contracts.sh"; exit 1; }
  rm -f "$tmp"
  python3 scripts/known-fields.py
}
skip machines || {
  step "lifecycle diagrams up to date"
  tmp=$(mktemp -d); cargo run -q --locked -p chausar-cli -- machines "$tmp"
  diff -ru docs/machines "$tmp" || { echo "docs/machines is stale: run chausar machines docs/machines"; exit 1; }
  rm -rf "$tmp"
}
skip ui || {
  step "ui: typecheck, lint, format, tests, build"
  (cd ui && { [ -d node_modules ] || npm ci --no-audit --no-fund; } && npm run check && npm run build)
}
skip licences || {
  step "licences (Rust and UI)"
  cargo deny check licenses bans sources
  node scripts/ui-licences.mjs
}
skip deny || { step "dependency audit"; cargo deny check advisories; (cd ui && npm audit --omit=dev --audit-level=high); }
echo; echo "All checks passed."
