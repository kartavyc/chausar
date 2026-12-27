#!/bin/sh
# Commits exactly the named files on top of the newest commit, whatever lies in the shared index.
# Several people share this checkout: an index made from an older commit takes their work out again.
#   scripts/save.sh message.txt crates/a/src/x.rs docs/y.md
#   scripts/save.sh message.txt ui/hi.ts=/tmp/only-my-lines.ts@1a2b3c4     content from another file,
#     made from that file as it was in commit 1a2b3c4. What others committed since is kept: the two
#     are merged, and where they touch the same lines nothing is committed.
# A file that is gone from the working copy is taken out. Says what it did; commits nothing on an error.
set -eu
root=$(git rev-parse --show-toplevel)
message=$1; shift
[ -s "$message" ] || { echo "The first argument is a file with the commit message." >&2; exit 1; }
[ $# -gt 0 ] || { echo "Name the files to commit." >&2; exit 1; }
index=$(mktemp -u "${TMPDIR:-/tmp}/save.XXXXXX")
trap 'rm -f "$index" "$index".*' EXIT
tries=0
while :; do
  head=$(git rev-parse HEAD)
  GIT_INDEX_FILE=$index git read-tree "$head"
  for a in "$@"; do
    path=${a%%=*}; from=${a#*=}
    case $a in
    *=*)
      base=${from##*@}
      if [ "$base" = "$from" ] || ! git cat-file -e "$base^{commit}" 2>/dev/null; then
        echo "Say which commit $from was made from: $path=$from@<commit>." >&2; exit 1
      fi
      from=${from%@*}
      [ -f "$from" ] || { echo "There is no $from." >&2; exit 1; }
      was=$(git rev-parse -q --verify "$base:$path" || true); is=$(git rev-parse -q --verify "$head:$path" || true)
      if [ "$was" != "$is" ]; then
        if [ -z "$was" ] || [ -z "$is" ]; then
          echo "$path was added or taken out since $base. Make your file from $head." >&2; exit 1
        fi
        git cat-file blob "$was" > "$index.was"; git cat-file blob "$is" > "$index.is"
        git merge-file -p "$from" "$index.was" "$index.is" > "$index.both" || {
          echo "$path: others changed the same lines since $base. Make your file from $head." >&2; exit 1; }
        [ ! -x "$from" ] || chmod +x "$index.both"
        from=$index.both
      fi ;;
    *) from=$root/$path ;;
    esac
    if [ -f "$from" ]; then
      mode=100644; [ -x "$from" ] && mode=100755
      blob=$(git hash-object -w "$from")
      GIT_INDEX_FILE=$index git update-index --add --cacheinfo "$mode,$blob,$path"
    elif git cat-file -e "$head:$path" 2>/dev/null && [ "$a" = "$path" ]; then
      GIT_INDEX_FILE=$index git update-index --force-remove "$path"
    else
      echo "There is no $from." >&2; exit 1
    fi
  done
  tree=$(GIT_INDEX_FILE=$index git write-tree)
  [ "$tree" != "$(git rev-parse "$head^{tree}")" ] || { echo "Nothing differs from the last commit." >&2; exit 1; }
  new=$(git commit-tree "$tree" -p "$head" -F "$message")
  # Only when nobody committed meanwhile; otherwise again, on top of theirs.
  if git update-ref -m "save: $(head -1 "$message")" HEAD "$new" "$head" 2>/dev/null; then break; fi
  tries=$((tries + 1)); [ "$tries" -lt 20 ] || { echo "Others keep committing. Try again." >&2; exit 1; }
done
# The shared index learns these files, and no others.
for a in "$@"; do
  path=${a%%=*}
  entry=$(git ls-tree "$new" -- "$path" | awk '{print $1","$3}')
  if [ -n "$entry" ]; then git update-index --add --cacheinfo "$entry,$path"; else git update-index --force-remove "$path"; fi
done
git show --stat --format='%h %s' "$new" | cat
