# When a browser tab goes to sleep

Chausar checks for idle tabs roughly every 30 seconds. A managed headless agent page can sleep after 15 minutes without use, or after 5 minutes while memory pressure is elevated. Opening more pages does not shorten that delay. The separate profile timeout can still stop an unused browser, but it waits for younger agent pages.

## Check the Mac running the engine

Run `/usr/sbin/sysctl -n kern.memorystatus_vm_pressure_level` on the engine host. This only reads the current level.

- `1` means normal. The next check uses 15 minutes, even if an earlier check saw pressure.
- `2` means warning and `4` means critical. Either allows sleep at 5 minutes.
- If the reading is unavailable or unfamiliar, Chausar waits 15 minutes. Other platforms use an available-memory estimate.

A current reading cannot explain an earlier sweep. A return to normal does not reload sleeping pages. Open the tab to reload just its saved address in its original profile. This resets its idle timer. If a tab stays awake, check for a live view, a draft, a selected file, playing media, an upload or download, a handoff or an active run. Chausar also waits when it cannot check a frame.

A sleeping tab can close an hour after **last use**, including time before sleep. The agent can request `keep: true` when opening a tab to prevent expiry. A browser crash or a manual stop starts no new expiry timer. A stopped private handoff cannot be replayed.

## Verify without stressing the host

Use disposable homes, a local Chrome for Testing executable in `CHAUSAR_CHROME`, and the offline Cargo cache. Run these focused checks from the repository root on macOS.

```sh
(
  set -eu
  test -x "$CHAUSAR_CHROME"
  d=$(mktemp -d /tmp/chausar-idle.XXXXXXXX)
  trap 'rm -rf "$d"' EXIT
  export CHAUSAR_HOME="$d/app" CODEX_HOME="$d/codex" TMPDIR="$d/tmp"
  mkdir -p "$CHAUSAR_HOME" "$CODEX_HOME" "$TMPDIR"
  unset CHAUSAR_LIVE_CODEX_HOME
  cargo test --locked --offline -p chausar-browser --lib hub::idle:: -- --include-ignored --nocapture --test-threads=1
  cargo test --locked --offline -p chausar-browser --test browser idle:: -- --nocapture --test-threads=1
)
```

The opt-in host check reads the kernel level. The timing checks use a manual clock, injected pressure changes, fictional loopback pages and independent Chromium profiles. They exercise browser loss and selective reopening. They do not force macOS into warning or critical pressure or test the packaged desktop interface.
