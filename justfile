# Chausar's tasks. `just` lists them. Tools live in tools-local/ (git-ignored).
set shell := ["sh", "-cu"]
export PATH := justfile_directory() + "/tools-local/bin:" + env_var("PATH")

default:
    @just --list

# Everything a change must pass (fmt, clippy, tests, contracts, UI, licences, audit)
check:
    scripts/check.sh

fmt:
    cargo fmt --all

test:
    cargo test --workspace

contracts:
    scripts/contracts.sh

# Licences, bans and sources (Rust) and the UI's production licences
licences:
    cargo deny check licenses bans sources
    node scripts/ui-licences.mjs

# Known vulnerabilities and unmaintained crates
audit:
    cargo deny check advisories

# CycloneDX SBOM into dist/sbom.cdx.json
sbom:
    python3 scripts/sbom.py

# Cold start, idle CPU and memory, op latency, queue throughput -> docs/verification/performance.md
perf:
    cargo build --release -p chausar-cli --target-dir target-infra
    python3 scripts/perf.py

# Static Linux engines (x86_64 and aarch64 musl) into dist/
linux:
    scripts/build-linux.sh

# Desktop .app and .dmg (ad-hoc signed here)
desktop:
    scripts/desktop.sh

# Two engines, a flaky network and a hard kill: nothing lost
remote-proof:
    scripts/remote-proof.sh

# Project-local developer tools
tools:
    cargo install --locked --root tools-local cargo-zigbuild@0.25.0 cargo-deny@0.22.3
