#!/usr/bin/env python3
"""Resolve the desktop comparison and check its local references."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
STATES = ("tested", "partial", "missing", "unverified", "deferred")


def read(name):
    return json.loads((ROOT / "ledger" / name).read_text(encoding="utf-8"))


def is_test(path):
    if not path.is_file():
        return False
    if "tests" in path.relative_to(ROOT).parts or path.name.endswith(".test.mjs"):
        return True
    # Rust also supports unit tests in a sibling module named tests.rs.
    return path.name == "tests.rs" and bool(
        re.search(r"(?m)^\s*#\[(?:tokio::)?test(?:\(.*\))?\]", path.read_text(encoding="utf-8"))
    )


def validate(data, catalog):
    # OpenBot already has a requirements inventory. Do not maintain two sets
    # of names, platforms and upstream references that can silently diverge.
    requirements = {row["id"]: row for row in catalog}
    rows = []
    for product, prefix in (("OpenBot", "OB-"), ("Rakazo", "RZ-")):
        source = data[product]
        if not re.fullmatch("[0-9a-f]{40}", source["revision"]):
            raise ValueError(f"{product} requires a pinned upstream revision")
        seen = set()
        for row in source["checks"]:
            key = row["id"]
            if not key.startswith(prefix) or key in seen:
                raise ValueError(f"Invalid or repeated comparison {key}")
            seen.add(key)
            if row["status"] not in STATES or not row["note"].strip():
                raise ValueError(f"Missing assessment for {key}")
            path = row["file"]
            local = (ROOT / path).resolve()
            if path and (Path(path).is_absolute() or ROOT not in local.parents or not local.exists()):
                raise ValueError(f"Missing or invalid local evidence for {key}: {path}")
            if row["status"] == "tested":
                if not is_test(local):
                    raise ValueError(f"{key} needs a test file")
            if product == "OpenBot":
                req = requirements[key]
                if type(req.get("priority")) is not int or req["priority"] not in (1, 2, 3):
                    raise ValueError(f"Missing or invalid priority for {key}")
                row = dict(row, name=req["capability"], upstream=req["evidence"], priority=req["priority"],
                           area=req["area"].replace("_", " ").capitalize(), platform=req["platform"])
            if not row["name"] or not row["upstream"] or not row["area"]:
                raise ValueError(f"Incomplete reference for {key}")
            rows.append(dict(row, project=product))
        if product == "OpenBot" and (seen != set(requirements) or len(catalog) != len(seen)):
            raise ValueError("OpenBot inventory and review differ. Review missing or duplicate rows.")
        if product == "Rakazo" and seen != {f"RZ-{n:03d}" for n in range(1, len(seen) + 1)}:
            raise ValueError("Rakazo review has missing rows")
    return rows


def main():
    parser = argparse.ArgumentParser(description="Check and list reviewed desktop capabilities.")
    parser.add_argument("--json", action="store_true", help="Write resolved comparison records")
    parser.add_argument("--status", choices=STATES, help="List specific findings")
    parser.add_argument("--tests", action="store_true", help="List tests supporting the tested rows")
    parser.add_argument("--project", choices=("OpenBot", "Rakazo"), help="Select one product")
    parser.add_argument("--priority", type=int, choices=(1, 2, 3), help="Select an OpenBot priority")
    parser.add_argument("--by-area", action="store_true", help="Break counts down by feature area")
    args = parser.parse_args()
    if args.priority:
        if args.project == "Rakazo":
            parser.error("Only OpenBot has priority ratings.")
        args.project = "OpenBot"
    if args.by_area and (args.tests or args.json or args.status):
        parser.error("Use --by-area with summary counts only.")
    data = read("status/desktop-comparison.json")
    rows = validate(data, read("openbot-parity.json"))
    if args.project:
        rows = [r for r in rows if r["project"] == args.project]
    if args.priority:
        rows = [r for r in rows if r["priority"] == args.priority]
    if args.status:
        rows = [r for r in rows if r["status"] == args.status]
    if args.json:
        json.dump(rows, sys.stdout, ensure_ascii=False, indent=2)
        print()
    elif args.tests:
        for path in sorted({r["file"] for r in rows if r["status"] == "tested"}):
            print(path)
    elif args.status:
        for r in rows:
            print(f'{r["id"]}  {r["name"]}\n  {r["note"]}')
    else:
        print("Local evidence only. Test coverage does not establish complete parity or live access.")
        for product in ([args.project] if args.project else ["OpenBot", "Rakazo"]):
            subset = [r for r in rows if r["project"] == product]
            counts = Counter(r["status"] for r in subset)
            totals = ", ".join(f"{counts[s]} {s}" for s in STATES)
            print(f'{product} {data[product]["revision"][:7]}  {totals}')
            if args.by_area:
                groups = {}
                for row in subset:
                    groups.setdefault(row["area"], Counter())[row["status"]] += 1
                width = max(len(name) for name in groups)
                print(f'{"Area":<{width}}' + "".join(f"{s:>12}" for s in (*STATES, "total")))
                for area, group in sorted(groups.items()):
                    print(f"{area:<{width}}" + "".join(f"{group[s]:12}" for s in STATES)
                          + f"{sum(group.values()):12}")


if __name__ == "__main__":
    main()
