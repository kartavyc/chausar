#!/bin/sh
# Run by Git after each commit (scripts/hooks.sh turns it on). Names new files lying beside what was
# just committed, because `git commit -- <paths>` leaves them out without a word.
beside=$(git diff-tree --root --no-commit-id --name-only -r HEAD |
  sed -nE 's,^((crates|playbooks|ui/src/features)/[^/]+)/.*,\1,p' | sort -u)
[ -n "$beside" ] || exit 0
new=$(echo "$beside" | xargs git ls-files --others --exclude-standard --)
[ -n "$new" ] || exit 0
echo "Not in Git yet, beside what you just committed. Does the commit need any of these?" >&2
echo "$new" | sed 's/^/  /' >&2
