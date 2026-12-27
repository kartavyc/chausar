"""Writes ledger/switchkar-results.json from what was really run, one line a case.

    python3 crates/careers/tests/cases/results.py <cases.json> [walk.json@commit ...]

`cases.json` is what `CASES_OUT=cases.json without.py` wrote: every case's test run with everything in
place, and run again without what protects the case. Each `walk.json` is what `WALK_OUT=walk.json`
made `tests/engine/week.py` or `move.py` write: the checks seen in a running engine, with the cases
each one shows; after the @ is the commit the walked engine was built from. Nothing here is typed in by hand, and a case that did not run is written as not run.
"""
import datetime, json, os, sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../.."))

ran = json.load(open(sys.argv[1]))
walks = [{**json.load(open(p)), "commit": at} for p, _, at in (a.partition("@") for a in sys.argv[2:])]
out, left = [], 0
for case in json.load(open(f"{ROOT}/ledger/switchkar-acceptance.json")):
    n = case["id"]
    t = ran["cases"].get(n)
    seen = [(w, c) for w in walks for c in w["checks"] if n in c["cases"]]
    passed = bool(t and t["passes"]) and all(c["ok"] for _, c in seen)
    left += not passed
    line = {
        "id": n,
        "result": "passed" if passed else "failed" if t else "not run",
        "proof": (["automatic test"] if t else []) + (["walked in a running engine"] if seen else []),
        "test": t and t["test"],
        "fails_without_its_protection": t and t["fails_without_its_protection"],
        "walked": [{"walk": w["walk"], "commit": w["commit"][:9], "seen": c["what"], "ok": c["ok"]} for w, c in seen],
        "commit": ran["commit"][:9],
        "on": datetime.date.today().isoformat(),
    }
    out.append(json.dumps(line, ensure_ascii=False))
with open(f"{ROOT}/ledger/switchkar-results.json", "w") as f:
    f.write("[\n" + ",\n".join(out) + "\n]\n")
print(f"{len(out) - left} of {len(out)} cases passed; {sum('walked in' in l for l in out)} of them were also walked")
sys.exit(1 if left else 0)
