# Performance

Measured by `scripts/perf.py` on 2026-12-16: Apple M6, Darwin 27.2.0, release build (41.2 MB binary). Each run uses a new temporary home; numbers are wall-clock from a local client over loopback HTTP.

## Start

| | median ms | p95 | p99 | max | runs |
|---|---|---|---|---|---|
| cold start, new home (create database, all migrations) to /health | 29.54 | 36.05 | 36.05 | 36.05 | 5 |
| warm start, existing home to /health | 28.51 | 29.86 | 29.86 | 29.86 | 5 |

## Idle

- Memory after start, idle: 35.7 MB resident
- CPU while idle over 30 s: 0.00 % of one core (ps resolution 10 ms, so under 0.04 % reads as 0)
- Memory after the latency and queue runs: 44.9 MB resident

## Operation latency

One client, keep-alive, sequential calls through `/api/op` (authentication, the Gate, the op and its transaction).

| op | median ms | p95 | p99 | max | calls |
|---|---|---|---|---|---|
| system.health | 0.33 | 0.58 | 0.67 | 1.65 | 1000 |
| devices.list | 0.10 | 0.25 | 0.64 | 4.88 | 1000 |
| workspaces.list | 0.11 | 0.22 | 0.30 | 0.56 | 1000 |
| workspaces.create (write) | 1.25 | 6.09 | 9.40 | 13.25 | 300 |

## Queue throughput

`diagnostics.soak` with 2000 steps and no pause: every step is a durable job run (claim, step, event, commit, reschedule). 2000 steps in 0.4 s, **4589 steps per second**.

Re-run with `just perf`.
