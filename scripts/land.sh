#!/bin/zsh
# Commit some files of a busy working folder with the generated files made new.
#   scripts/land.sh message.txt <path>...
#   scripts/land.sh message.txt path=/your/copy/file   when the shared file holds other people's open lines as well
# Puts the paths on top of the newest commit in a clean copy, makes ui/src/i18n/said/sentences.json and
# ui/src/contracts.ts new there, runs the field check, tsc and the screen's unit tests, and commits with
# scripts/save.sh only when all of it passes. It does not run the Rust tests: run those of your crate first.
# Your paths are taken as they are, so look at `git diff HEAD -- <path>` for other people's edits before.
set -u
M=${0:A:h:h}; msg=${1:A}; shift; cd $M
[ -f $msg ] && [ $# -gt 0 ] || { echo "usage: scripts/land.sh message.txt <path>..."; exit 1 }
W=$M/target/land.$$; trap 'rm -rf $W' EXIT # a folder of its own: several people land at once
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$M/target} CARGO_INCREMENTAL=0 CODEX_HOME=$(mktemp -d)
for try in 1 2 3; do
  B=$(git rev-parse HEAD); rm -rf $W; mkdir -p $W; git archive $B | tar -x -C $W; ln -s $M/ui/node_modules $W/ui/node_modules
  for a in "$@"; do f=${a%%=*}; mkdir -p $W/${f:h}; cp ${a#*=} $W/$f || exit 1; done
  cd $W; node scripts/said.mjs >/dev/null || exit 1
  python3 -I scripts/known-fields.py | tail -1
  cargo run --offline -q -p chausar-cli -- contracts ui/src/contracts.ts || { echo "contracts failed"; exit 1 }
  cd ui; npx tsc --noEmit | head -20; (( pipestatus[1] == 0 )) || exit 1
  npm test > $M/target/land.log 2>&1 || { /usr/bin/grep -E "FAIL|Tests|^\s+[-+] " $M/target/land.log | head -20; echo "log: $M/target/land.log"; exit 1 }
  cd $M
  git diff --name-only $B HEAD | /usr/bin/grep -qE "\.rs$|i18n|contracts|^ui/src" || break
  echo "somebody committed meanwhile, once more"
done
args=(); for a in "$@"; do f=${a%%=*}; args+=("$f=$W/$f@$B"); done
scripts/save.sh $msg $args "ui/src/i18n/said/sentences.json=$W/ui/src/i18n/said/sentences.json@$B" "ui/src/contracts.ts=$W/ui/src/contracts.ts@$B"
