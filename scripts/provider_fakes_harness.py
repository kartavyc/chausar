#!/usr/bin/env python3
"""Run Chausar's installed provider adapters against their offline fixtures."""
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
SUITES = (
    "acp", "acp_hermes", "acp_opencode", "claude", "codex", "codex_dispatch",
    "codex_stream", "compatible_setup", "openrouter", "parity_batch1", "scripted",
)


def main():
    with tempfile.TemporaryDirectory(prefix="chausar-providers-") as home:
        env = dict(os.environ, CARGO_NET_OFFLINE="true", CHAUSAR_HOME=home, CODEX_HOME=str(Path(home) / "codex"))
        env.pop("CHAUSAR_LIVE_CODEX_HOME", None)
        args = ["cargo", "test", "--offline", "--locked", "--no-fail-fast", "-p", "chausar-providers"]
        for suite in SUITES:
            args.extend(["--test", suite])
        start = time.monotonic()
        subprocess.run([*args, "--", "--test-threads=2"], cwd=ROOT, env=env, check=True)
        print(f"{len(SUITES)} offline suites passed in {time.monotonic() - start:.1f}s including build")


if __name__ == "__main__":
    main()
