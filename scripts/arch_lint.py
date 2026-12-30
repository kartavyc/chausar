#!/usr/bin/env python3
"""Check feature dependency declarations, layout file format and known secret patterns."""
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
    errors = []
    for toml in sorted((ROOT / "crates").glob("*/Cargo.toml")):
        text = toml.read_text()
        m_name = re.search(r'^name\s*=\s*"([^"]+)"', text, re.M)
        if not m_name:
            continue
        crate_name = m_name.group(1)
        if crate_name in INFRA_CRATES or ALLOWED_FEATURE_DEPS.get(crate_name, set()) is None:
            continue
        # Only inspect [dependencies], not [dev-dependencies]
        deps_section = text.split("[dev-dependencies]")[0]
        allowed = ALLOWED_FEATURE_DEPS.get(crate_name, set()) | INFRA_CRATES
        for dep in re.findall(r'^(chausar-[a-z0-9_-]+)\s*=', deps_section, re.M):
            if dep not in allowed:
                errors.append(f"forbidden crate dependency: {crate_name} -> {dep}")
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
        if len(parts) != 3 or len(parts[2]) != 64:
            errors.append(f"malformed layout.txt line: {line}")
    return errors


def check_no_plaintext_secrets_in_src() -> list[str]:
    errors = []
    secret_patterns = [
        re.compile(r'sk-live-[A-Za-z0-9]{20,}'),
        re.compile(r'ghp_[A-Za-z0-9]{36,}'),
        re.compile(r'-----BEGIN (RSA|EC|OPENSSH) PRIVATE KEY-----'),
    ]
    for folder in ["crates", "apps"]:
        for path in (ROOT / folder).rglob("*"):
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
