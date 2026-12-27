#!/bin/sh
# Chausar server installer. Usage (as root):
#   install.sh install <dir>   first install from <dir>/chausar, <dir>/chausar.service and <dir>/ui
#   install.sh upgrade <dir>   replace the binary and the app, keep the old ones, roll back if unhealthy
#   install.sh rollback        go back to the previous binary
#   install.sh status
# Environment: PREFIX (default /opt/chausar), DATA (default /var/lib/chausar),
#   NO_SYSTEMD=1 to skip systemd (containers, tests).
set -eu
PREFIX=${PREFIX:-/opt/chausar}
DATA=${DATA:-/var/lib/chausar}
BIN="$PREFIX/bin/chausar"
# The app's pages, served at / so a phone or browser gets the whole app, not the built-in page.
UI="$PREFIX/ui"
# The businesses in the marketplace, where the engine looks for them.
PLAYBOOKS="$PREFIX/share/chausar/playbooks"
UNIT=/etc/systemd/system/chausar.service
PORT=${PORT:-}

say() { printf '%s\n' "$*"; }
port() {
  if [ -n "$PORT" ]; then echo "$PORT"; return; fi
  if [ -f "$UNIT" ]; then sed -n 's/.*--addr [^ ]*:\([0-9]*\).*/\1/p' "$UNIT" | head -n1; else echo 4680; fi
}
# Healthy means /health answers with the version of the binary now installed, so an old engine
# that never stopped does not count.
healthy() {
  want=$("$BIN" --version 2>/dev/null | awk '{print $2}')
  i=0
  while [ $i -lt 30 ]; do
    if command -v curl >/dev/null 2>&1; then
      got=$(curl -fsS "http://127.0.0.1:$(port)/health" 2>/dev/null || true)
    else
      got=$(wget -qO- "http://127.0.0.1:$(port)/health" 2>/dev/null || true)
    fi
    case "$got" in *"\"version\":\"$want\""*) return 0 ;; esac
    i=$((i + 1)); sleep 1
  done
  return 1
}
restart() {
  if [ "${NO_SYSTEMD:-}" = 1 ]; then
    # No service manager: the engine runs detached under this user.
    "$BIN" --home "$DATA" stop --wait 30 >/dev/null 2>&1 || true
    if [ -f "$UI/index.html" ]; then
      "$BIN" --home "$DATA" start --addr "127.0.0.1:$(port)" --ui "$UI" >/dev/null 2>&1 || true
    else
      "$BIN" --home "$DATA" start --addr "127.0.0.1:$(port)" >/dev/null 2>&1 || true
    fi
  else
    systemctl restart chausar.service
  fi
}
ensure_user() {
  if [ "${NO_SYSTEMD:-}" = 1 ]; then return; fi
  id chausar >/dev/null 2>&1 || useradd --system --home-dir "$DATA" --shell /usr/sbin/nologin chausar
  mkdir -p "$DATA"; chown chausar:chausar "$DATA"; chmod 700 "$DATA"
}
# Put <dir>/ui and <dir>/playbooks in place, keeping the ones before as ui.prev and playbooks.prev.
put_folder() { # put_folder <from> <to>
  rm -rf "$2.new"; mkdir -p "$(dirname "$2")"; cp -R "$1" "$2.new"; chmod -R a+rX "$2.new"
  if [ -d "$2" ]; then rm -rf "$2.prev"; mv "$2" "$2.prev"; fi
  mv "$2.new" "$2"
}
put_ui() {
  if [ -f "$1/ui/index.html" ]; then put_folder "$1/ui" "$UI"; fi
  if [ -d "$1/playbooks" ]; then put_folder "$1/playbooks" "$PLAYBOOKS"; fi
}
back_folder() {
  [ -d "$1.prev" ] || return 0
  rm -rf "$1.failed"; [ -d "$1" ] && mv "$1" "$1.failed"
  mv "$1.prev" "$1"; [ -d "$1.failed" ] && mv "$1.failed" "$1.prev"
  return 0
}
back_ui() { back_folder "$UI"; back_folder "$PLAYBOOKS"; }
check_binary() {
  "$1" --version >/dev/null 2>&1 || { say "The new binary does not run on this server ($(uname -m))."; exit 1; }
}

cmd=${1:-status}
case "$cmd" in
  install)
    src=${2:?folder with chausar and chausar.service}
    check_binary "$src/chausar"
    ensure_user
    mkdir -p "$PREFIX/bin"
    install -m 0755 "$src/chausar" "$BIN"
    put_ui "$src"
    if [ "${NO_SYSTEMD:-}" != 1 ]; then
      install -m 0644 "$src/chausar.service" "$UNIT"
      systemctl daemon-reload
      systemctl enable --now chausar.service
    else
      restart
    fi
    healthy && say "$("$BIN" --version) is running." || { say "Chausar did not become healthy; see: journalctl -u chausar"; exit 1; }
    ;;
  upgrade)
    src=${2:?folder with chausar}
    check_binary "$src/chausar"
    [ -x "$BIN" ] || { say "Chausar is not installed here; use install."; exit 1; }
    # Back up the data before the new version migrates it.
    if [ "${NO_SYSTEMD:-}" != 1 ]; then
      su -s /bin/sh chausar -c "$BIN --home $DATA backup" || { say "The backup did not work, so the upgrade stopped. Nothing changed."; exit 1; }
    else
      "$BIN" --home "$DATA" backup >/dev/null || { say "The backup did not work, so the upgrade stopped. Nothing changed."; exit 1; }
    fi
    cp -p "$BIN" "$BIN.prev"
    # Stop with the binary that started it.
    [ "${NO_SYSTEMD:-}" = 1 ] && { "$BIN" --home "$DATA" stop --wait 30 >/dev/null 2>&1 || true; }
    install -m 0755 "$src/chausar" "$BIN.new"
    mv -f "$BIN.new" "$BIN"
    put_ui "$src"
    [ -f "$src/chausar.service" ] && [ "${NO_SYSTEMD:-}" != 1 ] && install -m 0644 "$src/chausar.service" "$UNIT" && systemctl daemon-reload
    restart
    if healthy; then
      say "Upgraded to $("$BIN" --version). The previous binary is kept as $BIN.prev."
    else
      say "The new version did not become healthy. Rolling back."
      mv -f "$BIN.prev" "$BIN"; back_ui; restart
      healthy && say "Rolled back to $("$BIN" --version)." || say "Rollback did not become healthy either; see journalctl -u chausar."
      exit 1
    fi
    ;;
  rollback)
    [ -x "$BIN.prev" ] || { say "There is no previous binary to go back to."; exit 1; }
    mv -f "$BIN" "$BIN.failed"; mv -f "$BIN.prev" "$BIN"; mv -f "$BIN.failed" "$BIN.prev"
    back_ui
    restart
    healthy && say "Now running $("$BIN" --version)." || { say "Not healthy after rollback; see journalctl -u chausar."; exit 1; }
    ;;
  status)
    [ -x "$BIN" ] && "$BIN" --home "$DATA" status || say "Chausar is not installed in $PREFIX."
    ;;
  *) say "unknown command: $cmd"; exit 2 ;;
esac
