#!/usr/bin/env python3
"""Validate catalog packages, lock skill versions in ledger/skills-lock.json, and emit
a deterministic signed-ready manifest digest (OB-developer-001).

Usage:
  python3 scripts/build_catalog_lock.py          # write lockfile & manifest
  python3 scripts/build_catalog_lock.py --check  # CI verification mode
"""
import argparse
import hashlib
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CATALOG = ROOT / "catalog"
LOCK_FILE = ROOT / "ledger" / "skills-lock.json"
MANIFEST_FILE = ROOT / "ledger" / "catalog-manifest.json"


def hash_dir(folder: pathlib.Path) -> tuple[str, dict[str, str]]:
    files: dict[str, str] = {}
    h = hashlib.sha256()
    for p in sorted(folder.rglob("*")):
        if p.is_symlink():
            raise ValueError(f"catalog links are not permitted: {p}")
        if p.is_file():
            rel = p.relative_to(folder).as_posix()
            data = p.read_bytes()
            digest = hashlib.sha256(data).hexdigest()
            files[rel] = digest
            h.update(rel.encode() + b"\0" + digest.encode() + b"\n")
    return h.hexdigest(), files


def build() -> tuple[dict, dict]:
    skills_lock: dict[str, dict] = {}
    packages: list[dict] = []
    for kind_dir in sorted(p for p in CATALOG.iterdir() if p.is_dir()):
        if kind_dir.is_symlink():
            raise ValueError(f"catalog links are not permitted: {kind_dir}")
        kind = kind_dir.name
        for pkg_dir in sorted(p for p in kind_dir.iterdir() if p.is_dir()):
            if pkg_dir.is_symlink():
                raise ValueError(f"catalog links are not permitted: {pkg_dir}")
            pkg_hash, files = hash_dir(pkg_dir)
            if not files:
                raise ValueError(f"empty catalog package {pkg_dir}")
            entry = {
                "kind": kind,
                "id": pkg_dir.name,
                "sha256": pkg_hash,
                "file_count": len(files),
                "files": files,
            }
            packages.append(entry)
            if kind == "skills":
                skills_lock[pkg_dir.name] = {
                    "sha256": pkg_hash,
                    "files": files,
                }
    manifest_body = {"schema_version": 1, "package_count": len(packages), "packages": packages}
    manifest_digest = hashlib.sha256(
        json.dumps(manifest_body, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()
    manifest_body["manifest_sha256"] = manifest_digest
    lock_doc = {
        "schema_version": 1,
        "skill_count": len(skills_lock),
        "skills": skills_lock,
    }
    return lock_doc, manifest_body


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    lock_doc, manifest_doc = build()
    lock_text = json.dumps(lock_doc, indent=2, sort_keys=True) + "\n"
    manifest_text = json.dumps(manifest_doc, indent=2, sort_keys=True) + "\n"
    if args.check:
        if not LOCK_FILE.exists() or LOCK_FILE.read_text() != lock_text:
            print("FAIL: ledger/skills-lock.json is out of date", file=sys.stderr)
            return 1
        if not MANIFEST_FILE.exists() or MANIFEST_FILE.read_text() != manifest_text:
            print("FAIL: ledger/catalog-manifest.json is out of date", file=sys.stderr)
            return 1
        print(f"OK: {manifest_doc['package_count']} catalog packages and {lock_doc['skill_count']} locked skills verified")
        return 0
    LOCK_FILE.write_text(lock_text)
    MANIFEST_FILE.write_text(manifest_text)
    print(f"Wrote {LOCK_FILE.name} ({lock_doc['skill_count']} skills) and {MANIFEST_FILE.name} ({manifest_doc['package_count']} packages)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
