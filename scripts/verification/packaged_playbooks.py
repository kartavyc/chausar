"""Run all shipped business scenarios with the Mac app's own engine and local stand-ins.

Run after check-desktop-package.mjs on a trusted build from this checkout.
python3 scripts/verification/packaged_playbooks.py dist/desktop/next/Chausar.app > results.json
"""

import argparse
import json
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory


def inventory(root):
    return {
        manifest.parent.name: sorted(path.relative_to(manifest.parent).as_posix()
                                     for path in (manifest.parent / "tests").glob("*.yaml"))
        for manifest in sorted(root.glob("*/playbook.yaml"))
    }


def assess(report, files):
    scenarios = report["scenarios"]
    if not files or sorted(s["file"] for s in scenarios) != files:
        raise ValueError("The reported scenarios do not match the shipped tests")
    if (report["verdict"] != "pass" or report["errors"] or report["blocked"]
            or any(s["failed"] or s["blocked"] or s["passed"] <= 0 for s in scenarios)):
        failed = [s["file"] for s in scenarios if s["failed"] or s["blocked"] or s["passed"] <= 0]
        raise ValueError(f"Errors {report['errors']}, blocked {report['blocked']}, incomplete {failed}")
    # Avoid copying individual transcripts or any business records into the summary.
    return {
        "version": report["version"],
        "warnings": report["warnings"],
        "checks": sum(s["passed"] for s in scenarios),
        "scenarios": [{"file": s["file"], "passed": s["passed"]} for s in scenarios],
    }


def check(engine, book, files):
    with TemporaryDirectory(prefix="chausar-business-") as tmp:
        # No owner settings, sign-ins or provider programs from the invoking shell.
        env = {"TMPDIR": tmp, "HOME": tmp, "CHAUSAR_KEY": "file",
               "CHAUSAR_HOME": str(Path(tmp) / "test"), "CODEX_HOME": str(Path(tmp) / "codex"),
               "PATH": "/usr/bin:/bin", "LANG": "en_US.UTF-8"}
        run = subprocess.run(
            [engine, "playbook", "check", "--strict", "--json", book],
            env=env, cwd=tmp, timeout=300, capture_output=True,
        )
        if run.returncode and not run.stdout:
            raise ValueError(f"playbook check exited with status {run.returncode}")
        result = assess(json.loads(run.stdout), files)
        if run.returncode:
            raise ValueError(f"playbook check exited with status {run.returncode}")
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("--jobs", type=int, default=2, choices=range(1, 9))
    args = parser.parse_args()
    contents = args.app.resolve() / "Contents"
    engine = contents / "MacOS/chausar"
    books = contents / "Resources/playbooks"
    expected = inventory(Path(__file__).resolve().parents[2] / "playbooks")
    if not engine.is_file() or not expected or inventory(books) != expected:
        parser.error("Missing engine or playbook inventory differs from checkout")
    passed, failed = {}, {}
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        runs = {name: pool.submit(check, engine, books / name, files)
                for name, files in expected.items()}
        for name, run in runs.items():
            try:
                passed[name] = run.result()
            except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
                failed[name] = str(error)
            print("FAIL" if name in failed else "PASS", name, file=sys.stderr, flush=True)
    totals = {
        "playbooks": len(expected), "passed": len(passed), "failed": len(failed),
        "scenarios": sum(len(r["scenarios"]) for r in passed.values()),
        "checks": sum(r["checks"] for r in passed.values()),
        "warnings": sum(r["warnings"] for r in passed.values()),
    }
    print(json.dumps(dict(totals=totals, passed=passed, failed=failed), indent=2))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
