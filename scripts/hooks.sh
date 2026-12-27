#!/bin/sh
# Turns on this repository's Git hooks for this checkout.
set -eu
hook="$(git rev-parse --git-path hooks)/post-commit"
if [ -e "$hook" ] && ! grep -q forgotten.sh "$hook"; then echo "$hook already exists; left alone." >&2; exit 1; fi
printf '#!/bin/sh\nexec "$(git rev-parse --show-toplevel)/scripts/forgotten.sh"\n' > "$hook"
chmod +x "$hook"
echo "On: Git now names files you may have forgotten after each commit."
