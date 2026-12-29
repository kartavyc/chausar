#!/bin/sh
set -eu
cd "$(dirname "$0")"
reader_tmp=$(mktemp -d)
trap 'rm -rf "$reader_tmp"' EXIT
export HOME="$reader_tmp/user" CHAUSAR_HOME="$reader_tmp/local" CODEX_HOME="$reader_tmp/codex"
export CFFIXED_USER_HOME="$HOME" TMPDIR="$reader_tmp/tmp"
mkdir -p "$HOME" "$CHAUSAR_HOME" "$CODEX_HOME" "$TMPDIR"
clang -mmacosx-version-min=12.0 -fobjc-arc -fblocks -Wall -Wextra -Werror \
    -framework AppKit -framework ApplicationServices -framework AVFoundation \
    -framework Carbon -framework Foundation selection_reader.m ../src/selection_panel.m -o "$reader_tmp/selection-reader-tests"
"$reader_tmp/selection-reader-tests"
