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

Then, in the desktop app, add the server with the code it printed (Settings, Servers). There you
see whether it answers, its version, when it was last seen, what runs on it, and what to do when
something is wrong; you can give a workspace's work to it and take it back. Or run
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
See the comments in it; keep the published port on `127.0.0.1` and use one of the ways above to
reach it.

## Tried on this computer

`scripts/deploy-proof.sh` runs `install.sh` against a throwaway folder and port, without systemd:
install, an upgrade, a broken upgrade that rolls back by itself, a rollback by hand and a restore
from the backup the upgrade made, and that `/` serves the app each time. What only a real server
can show is in docs/verification/remote.md.

## Without systemd

`NO_SYSTEMD=1 PREFIX=$HOME/chausar DATA=$HOME/chausar-data sh install.sh install <dir>` runs the
engine detached as your own user. `upgrade`, `rollback` and `status` work the same way.
