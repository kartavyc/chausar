#!/bin/sh
set -eu
cd "$(dirname "$0")"
dock_tmp=$(mktemp -d)
trap 'rm -rf "$dock_tmp"' EXIT
clang -mmacosx-version-min=12.0 -fobjc-arc -fblocks -Wall -Wextra -Werror \
    -framework AppKit -framework CoreGraphics -framework Foundation \
    dock_placement.m -o "$dock_tmp/dock-placement"
mkdir "$dock_tmp/home" "$dock_tmp/app" "$dock_tmp/codex"
HOME="$dock_tmp/home" CFFIXED_USER_HOME="$dock_tmp/home" \
    CHAUSAR_HOME="$dock_tmp/app" CODEX_HOME="$dock_tmp/codex" "$dock_tmp/dock-placement"
