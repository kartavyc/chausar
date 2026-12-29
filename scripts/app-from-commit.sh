#!/bin/bash
# Build the committed desktop app with the packages already installed here. Requires Python 3.
#   scripts/app-from-commit.sh                  the .app in dist/desktop
#   BUNDLES=app,dmg scripts/app-from-commit.sh
#   scripts/app-from-commit.sh --local-fast    compile and package only, never place or launch
# Only the build cache is isolated. A launch requires disposable CHAUSAR_HOME and CODEX_HOME
# directories and a separate bundle identifier. Never use the owner's running engine or home.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
revision=$(git -C "$root" rev-parse HEAD)
commit=$(git -C "$root" rev-parse --short "$revision")
cache="$root/target/app"
target="$root/target-desktop"
export BUNDLES="${BUNDLES:-app}"
if [ "$#" = 1 ] && [ "$1" = --local-fast ]; then
  if [ "$BUNDLES" != app ] || [ "${UPDATER:-0}" != 0 ] || [ "${GITHUB_REF_TYPE:-}" = tag ] ||
     [ -n "${APPLE_SIGNING_IDENTITY:-}${TAURI_SIGNING_PRIVATE_KEY:-}" ] || [ "${SKIP_ENGINE:-}" = 1 ]; then
    echo "--local-fast is only for an ad-hoc local .app built from source." >&2
    exit 1
  fi
  cache="$root/target/app-local-fast"
  target="$cache/cargo"
  # Keep release behaviour (including the inspector guard), but trade optimisation for rebuild speed.
  # This version would cause the shell to replace a running engine in the same home.
  commit="local-fast.$commit"
  export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_OPT_LEVEL=1
  export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_INCREMENTAL=1
elif [ "$#" != 0 ]; then
  echo "Usage: scripts/app-from-commit.sh [--local-fast]" >&2
  exit 1
fi
for d in ui apps/desktop; do
  [ -d "$root/$d/node_modules" ] || { echo "Run npm ci in $d first." >&2; exit 1; }
done

# Keep the source path stable for Cargo. Hold the lock through packaging so another run
# cannot replace the tree mid-build. The OS releases it even if the builder is killed.
mkdir -p "$cache" "$target"
exec 9>>"$cache/build.lock"
python3 -c 'import fcntl; fcntl.flock(9, fcntl.LOCK_EX)'
src="$cache/src"
incoming="$cache/incoming"
previous="$cache/previous"
cleanup() {
  if [ ! -e "$src" ] && [ -d "$previous" ]; then mv "$previous" "$src"; fi
  rm -rf "$incoming" "$previous"
}
cleanup # Recover a hard stop between the two renames.
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

# Always extract into an empty tree. Ignore commit timestamps: even a checkout of an
# older revision needs fresh times on changed files. desktop.sh restores identical inputs.
mkdir "$incoming"
git -C "$root" archive "$revision" | tar -xm -C "$incoming"
ln -s "$root/ui/node_modules" "$incoming/ui/node_modules"
ln -s "$root/apps/desktop/node_modules" "$incoming/apps/desktop/node_modules"
ln -s "$target" "$incoming/target-desktop"
if [ -d "$src" ]; then mv "$src" "$previous"; fi
mv "$incoming" "$src"
if [ -d "$root/tools-local/ffmpeg" ]; then
  export CHAUSAR_VIDEO_DIR="${CHAUSAR_VIDEO_DIR:-$root/tools-local/ffmpeg}"
fi
export CHAUSAR_WHISPER="${CHAUSAR_WHISPER:-$root/tools-local/whisper}"
export CHAUSAR_COMMIT="$commit" CARGO_TARGET_DIR="$target"
if [ "$#" = 0 ]; then
  # The archived script only cleans its own dist directory.
  rm -f "$root"/dist/desktop/*.dmg
fi
"$src/scripts/desktop.sh" --from-commit "$@"
if [ "$#" = 0 ]; then
  case ",$BUNDLES," in
    *,dmg,*|*,all,*)
      mkdir -p "$root/dist/desktop"
      cp "$src"/dist/desktop/*.dmg "$root/dist/desktop/" || {
        status=$?
        rm -f "$root"/dist/desktop/*.dmg
        exit "$status"
      }
      ;;
  esac
  "$root/scripts/app-place.sh" "$src/dist/desktop/Chausar.app" "$commit"
fi
