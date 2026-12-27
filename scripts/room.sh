#!/bin/sh
# Makes room on the disk when many builds share it: removes the compiler's intermediate files that
# nobody has used for an hour, from this checkout's build folders. Cargo makes them again when it
# needs them. Says what is free afterwards; fails when that is less than 40 GB, so that nobody
# starts another build folder.
set -eu
cd "$(dirname "$0")/.."
for d in target*/debug/incremental target*/release/incremental; do
  [ -d "$d" ] && find "$d" -mindepth 1 -maxdepth 1 -type d -mmin +60 -exec rm -rf {} + 2>/dev/null || true
done
free=$(df -g . | awk 'NR==2 {print $4}')
echo "$free GB free"
[ "$free" -ge 40 ]
