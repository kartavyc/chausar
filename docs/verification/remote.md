# Remote engines: verified on one machine

`scripts/remote-proof.sh` (run 2026-12-16, debug build, two temporary homes on ports 48801 and 48802):

1. Engine B made a one-time owner code; engine A added B with `servers.add` and read its health.
2. Through A, `servers.call` gave B 60 numbered steps of durable work (one every 250 ms).
3. A viewer device paired with B and followed B's events through `scripts/flaky-proxy.py`, which
   cut every open connection roughly every 1.5 s (40 cuts in the run).
4. Engine A was stopped. B carried on.
5. B was killed with SIGKILL part-way and started again; the job resumed where it was.
6. Result: the follower saw steps 1 to 60 exactly once and in order, with increasing sequence
   numbers, after 14 reconnects; B reported `60/60 done`.

`deploy/install.sh` (run locally with `NO_SYSTEMD=1`, temporary prefix and data): install, upgrade
with a backup first, and an upgrade to a binary that never becomes healthy, which rolled back by
itself to the previous version (health must report the new version, so an engine that never
stopped does not count as healthy).

`chausar deploy admin@vps.example.invalid --dry-run` printed every ssh and scp step without
running any. No real server was contacted.

Static Linux builds: `scripts/build-linux.sh` produced `dist/chausar-x86_64-linux-musl` (44 MB)
and `dist/chausar-aarch64-linux-musl` (39 MB), both "statically linked" per `file`. They were not
run here (no Linux host or container runtime on this Mac).

Moving a workspace between two engines on this Mac (`crates/engine/tests/moves.rs`, 2026-12-16,
debug build, temporary homes, engines as separate processes):
- The sending engine was killed with SIGKILL right after each of the eight steps of a move.
- In no case was the workspace awake in both. After a restart it was awake in exactly one, and
  moving again finished.
- A workspace with one 1 GB file moved in 8 s. Highest memory seen (sampled every 50 ms): 103 MB
  sending, 140 MB receiving.
- `scripts/remote-proof.sh` did not move a workspace, and no move between two machines has been
  tried.
