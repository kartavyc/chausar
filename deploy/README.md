# Running Chausar on a server

A Chausar engine on a VPS keeps working when your laptop is closed. Your desktop app and phone
connect to it as devices. Nothing is open to the internet unless you choose it.

## What you need

- A Linux server, x86_64 or arm64, with systemd and ssh access as a user who can `sudo`.
  1 CPU and 1 GB of memory is enough; the engine idles at about 40 MB.
- On your computer: `ssh` set up for that server (a key, and an entry in `~/.ssh/config` helps).

## Deploy with one command

```sh
scripts/build-linux.sh                 # static binaries in dist/ (needs zig; `just tools` once)
(cd ui && npm run build)               # the app's pages in ui/dist, served at / on the server
chausar deploy me@my-server --dry-run  # shows every step and command, changes nothing
chausar deploy me@my-server            # installs, starts, checks health, prints a pairing code
```

`chausar deploy` uses your own ssh and nothing else. It copies the binary for the server's
architecture, the app's pages, `install.sh` and `chausar.service` to `/tmp/chausar-install`, then
runs `sudo sh install.sh install`. The engine runs as the `chausar` user, keeps its data in
`/var/lib/chausar`, listens on `127.0.0.1:4680` on the server, and serves the whole app at `/` from
`/opt/chausar/ui`, so a phone or browser paired with the server gets the app and not the small
built-in page. The deploy checks that before it finishes.

To open the server in the desktop app, use **Add a computer** in Chat or Agents, or **All computers**
if you have several saved logins. **Set up a Linux server** walks through deploy, tunnel and health
checks, and hands off to **Join by invitation**. With the tunnel open, append the printed code to
`http://127.0.0.1:4690/pair#code=`. Review the owner access before confirming. Use a distinct local
tunnel port for each saved server. The picker shows the tunnel address. `--name` on `chausar pair`
names the joining device, which an owner can rename in **Settings → Phones and computers** on the server.

To give a workspace’s work to the server and take it back, add it under **Settings → Servers** with
a fresh code. That page shows its status, version, last check and what runs on it. Or run
`chausar call servers.add '{"name":"VPS","url":"http://127.0.0.1:4690","code":"XXXX-XXXX"}'`
while the tunnel below is open.

## Reaching it

Pick one. The first needs nothing else.

1. **ssh tunnel (default).** `ssh -N -L 4690:127.0.0.1:4680 me@my-server`, then use
   `http://127.0.0.1:4690`. Traffic is encrypted by ssh and nothing is exposed.
2. **Tailscale.** Install it on the server and your devices, then serve the engine on the tailnet:
   `tailscale serve --bg --https=443 http://127.0.0.1:4680`. Add the tailnet name with
   `--host my-server.tailnet-name.ts.net` in `/etc/systemd/system/chausar.service`.
3. **Your own domain with HTTPS.** Put Caddy in front:
   ```
   chausar.example.com {
       reverse_proxy 127.0.0.1:4680
   }
   ```
   and add `--host chausar.example.com --origin https://chausar.example.com` to the service.
   Phones can then install the web app and receive push notifications.
4. **Cloudflare Tunnel.** `cloudflared tunnel --url http://127.0.0.1:4680` with a named tunnel and
   the same `--host`/`--origin` flags.
5. **Built-in TLS.** `--tls-cert fullchain.pem --tls-key privkey.pem --addr 0.0.0.0:4680
   --allow-remote`. Only use this if you manage the certificates yourself.

The engine refuses any `Host` it does not know (DNS rebinding) and any browser `Origin` it was not
told about, and refuses to listen on a public address without `--allow-remote`.

## Every day

```sh
chausar deploy me@my-server --upgrade     # backs up, replaces the binary and app, rolls back if unhealthy
chausar deploy me@my-server --rollback    # back to the previous binary and app
ssh me@my-server sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar status
ssh me@my-server sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar logs -f
```

From any paired engine, `servers.health` shows the server's version, database state, CPU, memory
and disk; `servers.logs` shows its recent log.

The engine makes a backup every day and keeps seven, in `/var/lib/chausar/backups`. Exit codes 3
(already running) and 4 (damaged data) stop systemd from restarting it in a loop; `chausar doctor`
explains what to do.

## Optional Linux display for agents

For a server without a monitor, run the engine under `deploy/agent_display.py` as a dedicated
unprivileged user. The normal install stays unchanged. The launcher requires Python 3.9+ and the
system tools `Xvfb` (with `-displayfd`), `xauth`, `openbox`, `xdotool` and `wmctrl`. It installs
nothing. With the engine stopped, run it in the foreground from the source tree

```sh
python3 deploy/agent_display.py --engine /opt/chausar/bin/chausar --home /var/lib/chausar
```

Each start gets a free local X11 display at 1280×800, a new access key and an Openbox window
manager. Use `--size 1920x1080` to change the size (640×480 through 2576×2576). The launcher
checks that clients without the key are refused before it starts `chausar serve` on
`127.0.0.1:4680`. X11 over TCP is off. There is no remote viewer. Chausar's app permissions,
approvals and stop controls still apply. The Linux adapter remains unverified and lacks screenshots
and accessibility actions.

All agents in one engine share its display. For another instance, choose another `--home` and
`--port`. Use separate OS accounts for separate trust boundaries. Processes under one account
can read each other's files. The engine keeps its data in `--home` and receives `CHAUSAR_*`
settings such as `CHAUSAR_UI`. The temporary desktop home, including app preferences and files
saved there, disappears at shutdown. Keep work in persistent workspace folders.

To use systemd, place the script at `/opt/chausar/bin/agent_display.py` and add this drop-in
to the supplied `chausar.service`. `KillMode=mixed` lets the launcher stop Chausar first.

```ini
[Service]
ExecStart=
ExecStart=/usr/bin/python3 /opt/chausar/bin/agent_display.py --engine /opt/chausar/bin/chausar --home /var/lib/chausar
KillMode=mixed
```

Reload systemd and restart the service to apply the drop-in. Remove it and repeat to disable.
For foreground runs, Ctrl+C, TERM or HUP stops the engine, Openbox and Xvfb in order. If either
display process exits, the launcher stops the engine and reports failure. Run the same command
again to restart. `python3 scripts/agent_display_test.py` checks this with local stand-ins.
On Linux, also verify an approved app appears in `computer.windows`, a second engine cannot see
it, Xvfb has no TCP listener, and stopping and restarting the service leaves no old processes
or keys.

## Moving work between engines

`servers.move_workspace` moves a workspace to the server: its agents, workflows and
routines then run there, also while your computer is off, and it is put away on your computer. There is
no screen for it yet (`docs/handover/servers-unfinished.patch`): the owner adds the other engine with
`chausar call servers.add` and moves with `chausar call servers.move_workspace`. This was tried between
two engines on one Mac, never with a real server. It
is never awake in both places. "Take it back" brings it home the same way. Your computer drives
both, so the server never needs to reach your computer. One agent alone cannot run elsewhere: the
workspace is the unit, because its agents share its data and nothing keeps two copies in step.

## Containers

`deploy/Containerfile` builds a `FROM scratch` image around the static binary and the app's pages.
For Linux Docker, follow the [seccomp and AppArmor guide](docker.md) to check the host,
run the headless engine as an ordinary user and verify confinement. Run
`python3 -B scripts/docker_engine_test.py` for the offline deployment checks.
The rootless Podman example in the Containerfile and the systemd install above remain separate.
Keep the published port on `127.0.0.1` and use one of the ways above to reach it.

## Tried on this computer

`scripts/deploy-proof.sh` runs `install.sh` against a throwaway folder and port, without systemd:
install, an upgrade, a broken upgrade that rolls back by itself, a rollback by hand and a restore
from the backup the upgrade made, and that `/` serves the app each time. What only a real server
can show is in docs/verification/remote.md.

## Without systemd

`NO_SYSTEMD=1 PREFIX=$HOME/chausar DATA=$HOME/chausar-data sh install.sh install <dir>` runs the
engine detached as your own user. `upgrade`, `rollback` and `status` work the same way.
