#!/bin/sh
set -eu
cd "$(dirname "$0")"
picker_tmp=$(mktemp -d)
trap 'rm -rf "$picker_tmp"' EXIT
clang -mmacosx-version-min=12.0 -fobjc-arc -fblocks -Wall -Wextra -Werror \
    -framework AppKit -framework ApplicationServices -framework Carbon -framework CoreGraphics \
    -framework Foundation element_picker.m -o "$picker_tmp/element-picker-tests"
"$picker_tmp/element-picker-tests"
