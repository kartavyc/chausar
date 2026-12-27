#!/bin/sh
set -eu
cd "$(dirname "$0")"
reader_tmp=$(mktemp -d)
trap 'rm -rf "$reader_tmp"' EXIT
clang -mmacosx-version-min=12.0 -fobjc-arc -fblocks -Wall -Wextra -Werror \
    -framework AppKit -framework ApplicationServices -framework AVFoundation \
    -framework Carbon -framework Foundation selection_reader.m -o "$reader_tmp/selection-reader-tests"
"$reader_tmp/selection-reader-tests"
