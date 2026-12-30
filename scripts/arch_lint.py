#!/usr/bin/env python3
"""Check feature dependency declarations, layout file format and known secret patterns."""
import json
import subprocess
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# Allowed direct cross-feature crate dependencies per docs/architecture.md
INFRA_CRATES = {"chausar-kernel", "chausar-net", "chausar-confine", "chausar-intent", "chausar-server", "chausar-files"}
ALLOWED_FEATURE_DEPS = {
    "chausar-agents": {"chausar-providers"},
    "chausar-outreach": {"chausar-connect"},
    "chausar-careers": {"chausar-connect", "chausar-outreach", "chausar-business"},
    "chausar-market": {"chausar-business", "chausar-connect", "chausar-outreach", "chausar-providers", "chausar-workflows"},
    "chausar-social": {"chausar-connect", "chausar-content"},
    "chausar-dashboards": {"chausar-business"},
    "chausar-plans": {"chausar-agents", "chausar-business", "chausar-market", "chausar-providers"},
    "chausar-engine": None,  # assembly crate may depend on all feature crates
    "chausar-cli": None,     # CLI assembly crate
}


def check_crate_boundaries() -> list[str]:
    # Cargo resolves target-specific entries, package renames, build dependencies
    # and workspace inheritance. No dependency downloads or build scripts.
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1",
    ], cwd=ROOT))
    errors = []
    for package in metadata["packages"]:
        name = package["name"]
        allowed = ALLOWED_FEATURE_DEPS.get(name, set())
        if allowed is None:
            continue
        for dep in package["dependencies"]:
            target = dep["name"]
            if (dep["kind"] != "dev" and target.startswith("chausar-")
                    and target not in INFRA_CRATES | allowed):
                errors.append(f"forbidden crate dependency: {name} -> {target}")
    return errors


def check_frozen_migrations() -> list[str]:
    errors = []
    layout = ROOT / "crates/engine/tests/layout.txt"
    if not layout.exists():
        return ["missing crates/engine/tests/layout.txt"]
    lines = [l.strip() for l in layout.read_text().splitlines() if l.strip() and not l.strip().startswith("#")]
    if len(lines) < 50:
        errors.append("layout.txt unexpectedly short")
    for line in lines:
        parts = line.split()
        if len(parts) != 3 or not re.fullmatch(r"[0-9a-f]{64}", parts[2]) or not parts[1].isdigit():
            errors.append(f"malformed layout.txt line: {line}")
    return errors


def check_no_plaintext_secrets_in_src() -> list[str]:
    errors = []
    secret_patterns = [
        re.compile(r'sk-live-[A-Za-z0-9]{20,}'),
        re.compile(r'ghp_[A-Za-z0-9]{36,}'),
        re.compile(r'-----BEGIN (RSA|EC|OPENSSH) PRIVATE KEY-----'),
    ]
    files = subprocess.check_output(["git", "ls-files", "-z", "--", "apps", "crates", "ui/src"], cwd=ROOT)
    for relative in files.decode().split("\0"):
        path = ROOT / relative
        if not path.is_file() or path.suffix not in {".rs", ".ts", ".tsx", ".js", ".mjs", ".py"}:
            continue
        if "tests" in path.parts or path.name.endswith(".test.mjs"):
            continue
        text = path.read_text(errors="ignore")
        for pat in secret_patterns:
            if pat.search(text):
                errors.append(f"possible hardcoded secret in {path.relative_to(ROOT)}")
    return errors


def main() -> int:
    errors = []
    errors.extend(check_crate_boundaries())
    errors.extend(check_frozen_migrations())
    errors.extend(check_no_plaintext_secrets_in_src())
    if errors:
        for e in errors:
            print(f"ARCH LINT FAIL: {e}", file=sys.stderr)
        return 1
    print("OK: dependency declarations, layout format and known secret pattern checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
