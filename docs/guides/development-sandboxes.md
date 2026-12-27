# Disposable development sandboxes

An owner can start a temporary Linux container for scratch development and tests. The container uses the host's Linux kernel. Use a VM or a separate host when a workload requires a stronger boundary.

## Configure the Linux engine

Run the engine under a dedicated, unprivileged service account. Give that account a normal rootless Podman installation, subordinate UID and GID mappings, a writable `HOME` and `XDG_RUNTIME_DIR`, and cgroup v2 delegation for CPU, memory and process limits. Podman must support seccomp, the `nomap` user namespace, and the container runtime timeout. The engine needs a stable `/etc/machine-id` and access to the account's original Podman storage to inspect or remove a sandbox after restart.

Set these environment variables on the engine service:

| Variable | Value |
| --- | --- |
| `CHAUSAR_SANDBOX_PODMAN` | Absolute path to the local Podman executable, such as `/usr/bin/podman`. |
| `CHAUSAR_SANDBOX_IMAGE` | Complete local image ID, in the form `sha256:` followed by 64 lowercase hexadecimal characters. |

Prepare the image under the same service account before enabling the feature. Include the tools and dependencies the workspace needs, a shell such as `/bin/sh`, and `/usr/bin/sleep`. The engine uses the pinned local image and never pulls. It starts the container as UID and GID 1000 with a fixed sleep process. The image's normal entrypoint and health checks are disabled.

The engine runs Podman locally with a cleared environment and an empty container configuration, default mount file and hooks directory. Each container has network access disabled, a read-only root filesystem and private namespaces. It runs without added capabilities or host workspace mounts. It has one CPU, 512 MiB of memory without additional swap, at most 128 processes, 256 MiB of writable scratch storage at `/workspace`, a 64 MiB `/tmp`, and 16 MiB of shared memory. Any additional dependency or project input must be prepared in the image or brought into scratch storage by the owner.

## Start, use and close

Run the operations in the selected Chausar workspace.

```sh
chausar call computer.sandbox_create '{"ttl_minutes":30}'
chausar call computer.sandbox_list '{}'
chausar call computer.sandbox_inspect '{"id":"SANDBOX_ID"}'
chausar call computer.sandbox_close '{"id":"SANDBOX_ID"}'
```

An authenticated owner's create call authorizes one start. An agent or workflow can request one. Every request from either needs the owner's approval of the exact image and lifetime, even when there is a standing permission. List, inspect and close are owner operations. The lifetime defaults to 30 minutes after reservation and can be set to 1–120 minutes. Each workspace can have up to two sandboxes queued, starting, active or awaiting removal.

Once inspection reports a running container, the owner can use its returned `container_name` from the Linux host. Run Podman as the same service account, with the same storage and environment.

```sh
CONTAINERS_CONF=/dev/null podman --remote=false exec --user 1000:1000 --workdir /workspace -it CONTAINER_NAME /bin/sh
```

Copy out any needed results before requesting close or reaching expiry. The worker removes the container and its scratch data when closed or expired. The runtime also bounds how long the container can run if the engine goes offline. Disk cleanup resumes when the engine and its original Podman storage are available. Inspect shows whether the runtime is reachable, and a sandbox with unconfirmed cleanup continues to occupy a slot. A sandbox stays with the engine that created it when a workspace moves.
