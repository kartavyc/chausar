#!/bin/zsh
# Every workspace test of one commit, in a clean copy, whatever is open in the working folder.
#   scripts/whole.sh [commit]      log: target/whole/<commit>.log; takes 30 to 90 minutes
set -u
M=${0:A:h:h}; C=$(git -C $M rev-parse --short ${1:-HEAD}) || exit 1
W=$M/target/whole; rm -rf $W/src; mkdir -p $W/src; git -C $M archive $C | tar -x -C $W/src
ln -s $M/ui/node_modules $W/src/ui/node_modules; [ -d $M/tools-local ] && ln -s $M/tools-local $W/src/tools-local; cd $W/src
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$M/target-infra} CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=${JOBS:-6} CODEX_HOME=$(mktemp -d)
cargo test --offline --locked --workspace --no-fail-fast > $W/$C.log 2>&1
/usr/bin/grep -E "^error|^test .*FAILED|^test result: FAILED|panicked" $W/$C.log | cut -c1-240
echo "$C: $(/usr/bin/grep -c '^test result: ok' $W/$C.log) result lines ok, $(/usr/bin/grep -c '^test result: FAILED' $W/$C.log) failed"
