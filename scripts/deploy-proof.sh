#!/bin/sh
# Proof, on this computer only, of what `chausar deploy` does on a server: deploy/install.sh run
# against a throwaway prefix, data folder and port, without systemd (NO_SYSTEMD=1), as it runs in a
# container. Nothing is contacted outside this computer and nothing is installed system-wide.
#   1. install: the engine answers /health with its own version and serves the whole app at /
#   2. data is made, then an upgrade: a backup first, the new binary and app in place, the old kept
#   3. rollback by hand goes to the previous binary and app
#   4. a failed upgrade (a new engine that never becomes healthy) rolls back by itself, data intact
#   5. restore from the backup the upgrade made: what was added after it is gone, what was before stays
# What only a real server can show is listed at the end of docs/verification/remote.md.
set -eu
cd "$(dirname "$0")/.."
REAL=${CHAUSAR_BIN:-$PWD/target-infra/debug/chausar}
UI_DIST=${UI_DIST:-$PWD/ui/dist}
ROOT=$(mktemp -d)
export PREFIX=$ROOT/opt DATA=$ROOT/data PORT=${PORT:-48861} NO_SYSTEMD=1 CHAUSAR_KEY=file
export CODEX_HOME=${CODEX_HOME:-$ROOT/codex-empty}
mkdir -p "$CODEX_HOME"
URL=http://127.0.0.1:$PORT
BIN=$PREFIX/bin/chausar
say() { printf '\n== %s\n' "$*"; }
fail() { printf 'FAILED: %s\n' "$*"; exit 1; }
cleanup() { "$REAL" --home "$DATA" stop --wait 30 >/dev/null 2>&1 || true; rm -rf "$ROOT"; }
trap cleanup EXIT
[ -x "$REAL" ] || fail "build the engine first: cargo build -p chausar-cli"
[ -f "$UI_DIST/index.html" ] || fail "build the app first: cd ui && npm run build"
call() { "$BIN" --home "$DATA" call --url "$URL" "$@"; }
check_clients() {
  curl -fsS "$URL/app" | grep -q 'id="root"' || fail "missing full web client at /app"
  curl -fsS "$URL/phone/" | grep -q 'src="./app.mjs"' || fail "missing phone shell"
  curl -fsS "$URL/phone/session-controller.mjs" | grep -q 'workspaces.sync_collections' || fail "missing phone session client"
  curl -fsS "$URL/phone/manifest.webmanifest" | grep -q 'share_target' || fail "missing phone manifest"
  curl -fsS "$URL/sw.js" | grep -q 'receiveShare' || fail "missing local share handler"
}

# A release folder as `chausar deploy` stages it: the engine, the service file and the app.
stage() { # stage <dir> <engine>
  mkdir -p "$1"; cp "$2" "$1/chausar"; chmod 755 "$1/chausar"
  cp deploy/chausar.service "$1/chausar.service"; cp -R "$UI_DIST" "$1/ui"; cp -R playbooks "$1/playbooks"
}
# An app folder that can be told apart from the real one.
marked_ui() { # marked_ui <dir> <mark>
  rm -rf "$1/ui"; cp -R "$UI_DIST" "$1/ui"; printf '%s\n' "$2" > "$1/ui/release.txt"
}

say "1. install"
stage "$ROOT/r1" "$REAL"; marked_ui "$ROOT/r1" one
sh deploy/install.sh install "$ROOT/r1"
curl -fsS "$URL/health"; echo
curl -fsS "$URL/" | grep -q 'id="root"' || fail "/ is the built-in page, not the app"
[ -f "$PREFIX/share/chausar/playbooks/overdue-payment-follow-up/playbook.yaml" ] || fail "the marketplace has no businesses in it"
check_clients
echo "/ serves the app (id=\"root\" found), release $(curl -fsS "$URL/release.txt")"

say "2. data, then an upgrade (backup first; new binary and app; old ones kept)"
call workspaces.create '{"name":"Before the upgrade","kind":"business"}' >/dev/null
stage "$ROOT/r2" "$REAL"; marked_ui "$ROOT/r2" two
sh deploy/install.sh upgrade "$ROOT/r2"
[ "$(curl -fsS "$URL/release.txt")" = two ] || fail "the new app is not served"
[ -x "$BIN.prev" ] && [ -d "$PREFIX/ui.prev" ] || fail "the previous binary or app was not kept"
BACKUP=$("$BIN" --home "$DATA" backups | awk 'NR==1{print $1}')
echo "backup made by the upgrade: $BACKUP"
call workspaces.list | grep -q "Before the upgrade" || fail "data lost in the upgrade"

say "3. rollback by hand"
sh deploy/install.sh rollback
[ "$(curl -fsS "$URL/release.txt")" = one ] || fail "rollback did not bring back the previous app"
check_clients
echo "back on release one"

say "4. a failed upgrade rolls back by itself"
cat > "$ROOT/broken" <<EOF
#!/bin/sh
# Says it is a newer version, but its engine never answers.
case "\$*" in *--version*) echo "chausar 9.9.9"; exit 0 ;; *" start"*|start*) exit 1 ;; esac
exec "$REAL" "\$@"
EOF
chmod 755 "$ROOT/broken"
stage "$ROOT/r3" "$ROOT/broken"; marked_ui "$ROOT/r3" three
if sh deploy/install.sh upgrade "$ROOT/r3"; then fail "a broken upgrade said it worked"; fi
curl -fsS "$URL/health" | grep -q "$("$REAL" --version | awk '{print $2}')" || fail "not healthy after the rollback"
[ "$(curl -fsS "$URL/release.txt")" = one ] || fail "the app was not rolled back with the binary"
call workspaces.list | grep -q "Before the upgrade" || fail "data lost in the failed upgrade"
check_clients
echo "rolled back: the engine and app of release one answer, data intact"

say "5. restore from the backup the upgrade made"
call workspaces.create '{"name":"After the backup","kind":"business"}' >/dev/null
"$BIN" --home "$DATA" stop --wait 30 >/dev/null
"$BIN" --home "$DATA" restore "$BACKUP"
"$BIN" --home "$DATA" start --addr "127.0.0.1:$PORT" --ui "$PREFIX/ui" >/dev/null
LIST=$(call workspaces.list)
echo "$LIST" | grep -q "Before the upgrade" || fail "the restore lost what was in the backup"
echo "$LIST" | grep -q "After the backup" && fail "the restore kept what came after the backup"
echo "restored: what was in the backup is there, what came after it is not"

check_clients
say "all five held"
