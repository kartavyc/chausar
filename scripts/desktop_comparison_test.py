"""The feature counts must reconcile with each original inventory."""
from collections import Counter
import json
from pathlib import Path
import runpy
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "desktop-comparison.py"


def report(*args):
    return subprocess.check_output([sys.executable, str(SCRIPT), *args], text=True)


class FeatureCounts(unittest.TestCase):
    def test_rust_test_modules_require_test_functions(self):
        is_test = runpy.run_path(str(SCRIPT))["is_test"]
        progress = ROOT / "crates/connect/src/mcp/progress"
        self.assertTrue(is_test(progress / "tests.rs"))
        self.assertFalse(is_test(progress.with_suffix(".rs")))
        self.assertFalse(is_test(ROOT / "crates/connect/tests"))

    def test_priorities_partition_openbot_only(self):
        inventory = json.loads((ROOT / "ledger" / "openbot-parity.json").read_text(encoding="utf-8"))
        expected = {row["id"]: row["priority"] for row in inventory}
        found = {}
        for priority in (1, 2, 3):
            rows = json.loads(report("--priority", str(priority), "--json"))
            for row in rows:
                self.assertEqual(row["project"], "OpenBot")
                self.assertNotIn(row["id"], found)
                self.assertEqual(row["priority"], priority)
                found[row["id"]] = priority
        self.assertEqual(found, expected)

    def test_area_totals_match_evidence_including_untested_rows(self):
        for project in ("OpenBot", "Rakazo"):
            items = json.loads(report("--project", project, "--json"))
            self.assertTrue(items)
            self.assertEqual({item["project"] for item in items}, {project})
            lines = report("--project", project, "--by-area").splitlines()
            states = lines[2].split()[1:-1]
            totals = {}
            for line in lines[3:]:
                area, *numbers = line.rsplit(None, len(states) + 1)
                by_status = Counter(item["status"] for item in items if item["area"] == area)
                self.assertEqual([int(n) for n in numbers[:-1]], [by_status[s] for s in states])
                self.assertEqual(sum(by_status.values()), int(numbers[-1]))
                totals[area] = int(numbers[-1])
            self.assertEqual(totals, Counter(item["area"] for item in items))

    def test_rakazo_has_no_invented_priority(self):
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--project", "Rakazo", "--priority", "1"],
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("Only OpenBot has priority ratings", result.stderr)


if __name__ == "__main__":
    unittest.main()
