#!/bin/sh
# Build the release engine, current UI and desktop bundle (ad-hoc signed on macOS).
#   scripts/desktop.sh            bundle for this machine
#   BUNDLES=app scripts/desktop.sh   only the .app
# Signed releases require UPDATER=1, feed, update key pair and platform credentials. See docs/desktop.md.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
previous=
local_fast=0
if [ "${1:-}" = --from-commit ]; then
  previous="$ROOT/../previous"
  if [ "${2:-}" = --local-fast ]; then local_fast=1; fi
elif [ "$#" != 0 ]; then
  echo "Use scripts/app-from-commit.sh --local-fast for an isolated local build." >&2
  exit 1
fi

# app-from-commit.sh provides the last build only for timestamp comparisons. Never
# copy from it, follow links (including node_modules) or trust size and time alone.
reuse_times() {
  [ -d "$previous" ] && [ ! -L "$previous" ] || return 0
  python3 - "$previous" "$@" <<'PYTHON'
import os
import stat
import sys

def identical(a, b):
    with open(a, "rb") as left, open(b, "rb") as right:
        while True:
            block = left.read(256 * 1024)
            if block != right.read(256 * 1024):
                return False
            if not block:
                return True

def restore(new, old):
    now = os.lstat(new)
    try:
        prior = os.lstat(old)
    except (FileNotFoundError, NotADirectoryError):
        return
    if now.st_mode != prior.st_mode:
        return
    if stat.S_ISDIR(now.st_mode):
        names = os.listdir(new)
        for name in names:
            restore(os.path.join(new, name), os.path.join(old, name))
        # Cargo watches entire directories, including deletions and renames.
        if set(names) != set(os.listdir(old)):
            return
    elif stat.S_ISREG(now.st_mode):
        if now.st_size != prior.st_size or not identical(new, old):
            return
    else:
        return
    os.utime(new, ns=(now.st_atime_ns, prior.st_mtime_ns))

previous = os.path.realpath(sys.argv[1])
for path in sys.argv[2:]:
    # The generated trees start below the root. Skip links in parent directories too.
    old = os.path.join(previous, path)
    parent = os.path.dirname(old)
    if os.path.realpath(parent) == parent:
        restore(path, old)
PYTHON
}
reuse_times .
node --test scripts/desktop-permissions.test.mjs
# Fail before building either binary when a signed release lacks its feed or credentials.
RELEASE_CONFIG=$(node scripts/desktop-updates.mjs)
HOST=$(rustc -vV | sed -n 's/^host: //p')
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target-infra}

# Every build has a name of its own: the app replaces a running engine that is not its own.
COMMIT=${CHAUSAR_COMMIT:-$(git rev-parse --short HEAD 2>/dev/null || echo local)}
[ -n "${CHAUSAR_COMMIT:-}" ] || git diff --quiet HEAD 2>/dev/null || COMMIT=$COMMIT.$(date +%s)
export CHAUSAR_BUILD="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)+$COMMIT"

echo "== engine $CHAUSAR_BUILD (release)"
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then export CHAUSAR_SIGNED_BUILD=1; fi
[ "${SKIP_ENGINE:-}" = 1 ] || cargo build --release -p chausar-cli
mkdir -p apps/desktop/src-tauri/binaries
EXT=""; case "$HOST" in *windows*) EXT=".exe";; esac
cp "$CARGO_TARGET_DIR/release/chausar$EXT" "apps/desktop/src-tauri/binaries/chausar-$HOST$EXT"
# The program that writes down speech goes beside the engine, when scripts/whisper.sh has built it.
WHISPER=${CHAUSAR_WHISPER:-$ROOT/tools-local/whisper}
BINS='"binaries/chausar"'
RESOURCES=''
if [ -x "$WHISPER/whisper-cli" ]; then
  cp "$WHISPER/whisper-cli" "apps/desktop/src-tauri/binaries/whisper-cli-$HOST"
  cat "$WHISPER/SOURCE.txt" "$WHISPER/LICENSE" > apps/desktop/src-tauri/binaries/whisper.cpp.txt
  BINS="$BINS,"'"binaries/whisper-cli"'
  RESOURCES='"binaries/whisper.cpp.txt":"licences/whisper.cpp.txt"'
else
  echo "no whisper-cli (scripts/whisper.sh builds it): this app asks for whisper.cpp to be installed"
fi

# Include the standalone video programs and their licence together, just like speech.
VIDEO=${CHAUSAR_VIDEO_DIR:-$ROOT/tools-local/ffmpeg}
if [ -d "$VIDEO" ]; then
  for name in ffmpeg ffprobe; do
    tool="$VIDEO/bin/$name$EXT"
    [ -x "$tool" ] || { echo "Missing $tool" >&2; exit 1; }
    version=$("$tool" -version)
    case "$version" in
      *--enable-gpl*|*--enable-nonfree*) echo "Use an LGPL build of $name" >&2; exit 1;;
      *--disable-gpl*--disable-nonfree*) ;;
      *) echo "Cannot verify the build options for $name" >&2; exit 1;;
    esac
    cp "$tool" "apps/desktop/src-tauri/binaries/$name-$HOST$EXT"
    BINS="$BINS,\"binaries/$name\""
  done
  cat "$VIDEO/SOURCE.txt" "$VIDEO/COPYING.LGPLv2.1" > apps/desktop/src-tauri/binaries/ffmpeg.txt
  RESOURCES="${RESOURCES:+$RESOURCES,}"'"binaries/ffmpeg.txt":"licences/ffmpeg.txt"'
elif [ -n "${CHAUSAR_VIDEO_DIR:-}" ]; then
  echo "Cannot find the requested video programs in $VIDEO" >&2; exit 1
else
  echo "No local FFmpeg build. This app will need video tools set up separately."
fi

echo "== frontend"
(cd ui && npm run build)
rm -rf apps/desktop/frontend; mkdir -p apps/desktop/frontend/icons
cp -R ui/dist/. apps/desktop/frontend/
cp crates/server/assets/icon.svg apps/desktop/frontend/icons/icon.svg
# Tauri watches these generated inputs too. Always build and verify them first.
reuse_times apps/desktop/frontend apps/desktop/src-tauri/binaries

echo "== bundle"
cd apps/desktop
[ -d node_modules ] || npm install --no-audit --no-fund
# Keep each JSON override as one argument, including signing identities containing spaces.
set -- --config '{"bundle":{"externalBin":['"$BINS"'],"resources":{'"$RESOURCES"'}}}'
if [ -n "$RELEASE_CONFIG" ]; then
  set -- "$@" --config "$RELEASE_CONFIG"
elif [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  ID_CONFIG=$(node -p 'JSON.stringify({bundle:{macOS:{signingIdentity:process.env.APPLE_SIGNING_IDENTITY}}})')
  set -- "$@" --config "$ID_CONFIG"
fi
# Only fresh Tauri outputs may pass the checks below. Leave the checked app in dist alone.
OUT=$ROOT/target-desktop/release/bundle
BUNDLES=${BUNDLES:-app,dmg}
case "$HOST" in
  *apple-darwin) rm -rf "$OUT/macos/Chausar.app" ;;
esac
rm -f "$OUT"/dmg/*.dmg "$ROOT"/dist/desktop/*.dmg
STARTED=$(node -p "Date.now()")
CARGO_TARGET_DIR=$ROOT/target-desktop npx tauri build --bundles "$BUNDLES" "$@"

if [ -n "$RELEASE_CONFIG" ]; then
  node "$ROOT/scripts/desktop-updates.mjs" check "$OUT" "$STARTED"
fi
mkdir -p "$ROOT/dist/desktop"
case "$HOST" in
  *apple-darwin)
    [ -d "$OUT/macos/Chausar.app" ] || { echo "Tauri did not produce Chausar.app" >&2; exit 1; }
    codesign --verify --deep --strict "$OUT/macos/Chausar.app"
    echo "signature ok ($(codesign -dv "$OUT/macos/Chausar.app" 2>&1 | sed -n 's/^Signature=//p'))"
    # Without them the marketplace has no business in it, and nothing says so.
    ls "$OUT"/macos/Chausar.app/Contents/Resources/playbooks/*/playbook.yaml >/dev/null || { echo "the app has no playbooks in it" >&2; exit 1; }
    if [ "$local_fast" = 1 ]; then
      echo "Local iteration only ($COMMIT). Build complete. The app was not launched."
      echo "Do not open this build against the owner's home. Launch tests require disposable CHAUSAR_HOME and CODEX_HOME directories and a separate bundle identifier."
      exit 0
    fi
    case ",$BUNDLES," in
      *,dmg,*|*,all,*)
        for dmg in "$OUT"/dmg/*.dmg; do
          [ -f "$dmg" ] && [ -s "$dmg" ] || { echo "Missing or empty installer: $dmg" >&2; exit 1; }
        done
        cp "$OUT"/dmg/*.dmg "$ROOT/dist/desktop/" || {
          status=$?
          rm -f "$ROOT"/dist/desktop/*.dmg
          exit "$status"
        }
        ;;
    esac
    "$ROOT/scripts/app-place.sh" "$OUT/macos/Chausar.app" "$COMMIT"
    ;;
esac
ls -la "$ROOT/dist/desktop"
