# Headless Chausar with Linux Docker

Use this path for the static engine, built-in web app and playbooks. The image has no
Electron, browser, shell or external agent runtime. Keep desktop and browser sandboxes
enabled on the devices that run them. This profile does not suit a desktop, a browser
container or the optional X11 service. Chausar's permissions and approvals still apply.

Use a trusted Linux host with native x86_64 or arm64, Python 3.9+, a current Docker
Engine (28+ for [loopback publishing](https://docs.docker.com/engine/network/port-publishing/)),
seccomp, AppArmor and its parser. Use an ordinary account with access to the local
Docker socket and an administrator for the host policy. Treat Docker access as host
administration. The helper targets `unix:///var/run/docker.sock` with direct UID mapping.
Use that daemon for every command below. Other containers on the bridge can reach the
engine inside Docker. Keep untrusted workloads off that network.

## Check the files without starting anything

From the source root, on macOS or Linux, run `python3 -B scripts/docker_engine_test.py`.
It checks the policy rules, Docker arguments and refusal cases with stand-ins. It also
checks the systemd unit and a temporary install with a fake engine and health reply.
On Linux, compile the profile without loading it or using a cache.

```sh
apparmor_parser -Q -K deploy/chausar.apparmor
```

The host files also ship beside the engine in the Linux server archives. Use a matching
set from a trusted build. [Docker reads seccomp JSON](https://docs.docker.com/engine/security/seccomp/)
on the client and selects a [named AppArmor profile](https://docs.docker.com/engine/security/apparmor/)
on the daemon host. Copying these files into an image would not apply them.

## Build and start locally

From a clean checkout, build the static engines and app as in the
[server guide](README.md). Check that the chosen binary is executable and that the
app, playbooks and CA bundle are readable by the numeric container user. On a
Debian or Ubuntu host with the usual CA bundle, run the following.

```sh
arch=$(uname -m)  # x86_64 or aarch64
cp -L /etc/ssl/certs/ca-certificates.crt deploy/ca-certificates.crt
docker --host=unix:///var/run/docker.sock build -f deploy/Containerfile \
  --build-arg ARCH="$arch" -t chausar:local .
```

Review the profile first. The next administrator command loads or replaces the named
policy on this host, affecting every process using that name. Repeat it after reboot
or use your distribution's AppArmor startup configuration. Use new private directories
for a first trial. Keep them outside the checkout.

```sh
sudo apparmor_parser -r -K deploy/chausar.apparmor
state=$(mktemp -d)
mkdir -m 700 "$state/data" "$state/marks"
python3 deploy/docker_engine.py "$state"
python3 deploy/docker_engine.py "$state" --run
```

For a permanent install, create a dedicated private state directory on persistent
storage instead of using `mktemp`. Reuse the same two directories each time.
`data` holds the database, file key, files and backups. `marks` holds independent
sealed recovery records at `/.chausar-marks`. Keep these when restoring the home.
Rolling both back together can hide a restore. Never share them between engines.

Without `--run`, the helper checks paths, the seccomp default, Docker features and
the loaded profile name and mode. If the profile list is restricted, it tries
`sudo -n /usr/bin/grep` for that exact entry. Authorize that read first if necessary.
It cannot verify the contents of the loaded policy by name. With `--run` it repeats
the checks and starts only the existing `chausar:local` image. Docker errors are
returned directly. There is no automatic retry with weaker settings.

## Verify on a disposable Linux host

These steps still need a real kernel and Docker on each architecture. Wait for
`healthy` in the first command. Run the checks against the same local socket.

```sh
local_docker() { docker --host=unix:///var/run/docker.sock "$@"; }
local_docker inspect -f '{{.State.Health.Status}} {{.AppArmorProfile}} {{.HostConfig.ReadonlyRootfs}} {{.HostConfig.CapDrop}}' chausar
local_docker port chausar 4680/tcp
pid=$(local_docker inspect -f '{{.State.Pid}}' chausar)
sudo cat "/proc/$pid/attr/apparmor/current"
sudo grep -E '^(Uid|CapEff|NoNewPrivs|Seccomp):' "/proc/$pid/status"
curl -fsS http://127.0.0.1:4680/health
curl -fsS http://127.0.0.1:4680/ | grep -q 'id="root"'
local_docker exec chausar /chausar call system.resources
local_docker exec chausar /chausar backup
local_docker restart chausar
```

Expect `healthy chausar-engine true [ALL]`, only `127.0.0.1:4680`, the
`chausar-engine (enforce)` label, nonzero UIDs, zero effective capabilities,
`NoNewPrivs: 1` and `Seccomp: 2`. On older kernels read `/proc/$pid/attr/current`
if the AppArmor-specific file is absent. Filter mode alone cannot identify the
policy. Check `local_docker inspect -f '{{json .HostConfig.SecurityOpt}}' chausar` for
the custom seccomp rules, AppArmor name and no-new-privileges. After restart,
check health again, check `local_docker exec chausar /chausar backups` for the same
backup and confirm a sealed record exists under `"$state/marks"`. Check the
marketplace, a local test DNS/HTTPS endpoint and graceful stop on both architectures.
For pairing use `local_docker exec chausar /chausar pair --role owner --minutes 5` privately
and the [SSH tunnel](README.md#reaching-it). Keep the code out of logs.

If anything fails, stop the trial with `local_docker stop chausar`. Inspect
`local_docker logs chausar` and the host kernel journal for denials. Check image
architecture, directory ownership, CA bundle and the exact profile loaded before
retesting. Use `local_docker rm chausar` after stopping to recreate the container with
new rules. Only after all users of the policy have stopped, an administrator can
unload the temporary policy with `sudo apparmor_parser -R deploy/chausar.apparmor`.
For a host without these features or with remapped IDs, use the separate
[systemd setup](README.md) or the rootless Podman example in `Containerfile`.
Those paths do not apply this pair of policies.

## What the policies permit

- The native seccomp allowlist returns EPERM by default. It covers static startup,
  Tokio threads, SQLite and backup I/O, signals, timers and IP networking. The
  [clone](https://man7.org/linux/man-pages/man2/clone.2.html) argument mask
  `0xff83f0ff` requires `CLONE_THREAD` (`0x10000`) and permits only the other
  thread flags used by musl. It rejects namespace flags. `clone3` returns ENOSYS
  so callers can fall back to filtered `clone`. Socket rules check the family
  (2 or 10) and low four type bits (1 or 2), preserving nonblocking and close-on-exec.
- AppArmor permits only `/chausar` to execute, inheriting confinement on restore.
  It limits writes to engine data, recovery records, temporary files and `/dev/null`.
  The UI, playbooks, DNS and CA files and selected resource counters are read-only.
  TCP and UDP access is not a destination allowlist. Use separate network controls
  for egress restrictions. No capabilities, host mounts beyond the two state
  directories, Docker socket or sandbox-disabling flags are needed inside the image.

## Compose and a private Umbrel host

After building the local image, loading the named profile and preparing the two state directories above, run the following from the repository root with the local Docker daemon. The service uses the image health check and publishes only on loopback.

```sh
export CHAUSAR_UID="$(id -u)" CHAUSAR_GID="$(id -g)" CHAUSAR_STATE="$state"
docker compose -f deploy/docker-compose.yml config
docker compose -f deploy/docker-compose.yml up -d
```

For an Umbrel development installation, build the same local image on the node and prepare private `data` and `marks` directories under the app directory owned by UID and GID 1000 before installing the [local bundle](umbrel/umbrel-app.yml). Use the authenticated proxy. No port is published directly by that bundle. It uses the node’s default container profiles. Check the proxy, pairing, volume permissions and a stop/start cycle on the target node. A store release would also need a published image pinned by digest.

The [ECS template](aws-ecs/README.md) targets one dedicated host.
