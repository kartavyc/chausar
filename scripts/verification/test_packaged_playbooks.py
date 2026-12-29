"""Run with python3 -m unittest scripts.verification.test_packaged_playbooks."""

from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from scripts.verification.packaged_playbooks import assess, inventory


class PackagedPlaybooks(TestCase):
    def setUp(self):
        self.scenario = dict(file="tests/sample.yaml", passed=1, failed=0, blocked=0,
                             transcript=[{"text": "example"}])
        self.report = dict(scenarios=[self.scenario], version="1", verdict="pass",
                           errors=0, warnings=1, blocked=0)
        self.files = [self.scenario["file"]]

    def test_only_totals_and_file_names_leave_the_scenario(self):
        self.assertEqual(assess(self.report, self.files), {
            "checks": 1, "warnings": 1, "version": "1",
            "scenarios": [{"file": "tests/sample.yaml", "passed": 1}],
        })

    def test_missing_or_duplicate_scenarios_fail_even_when_counts_match(self):
        with self.assertRaises(ValueError):
            assess(self.report, [])
        with self.assertRaises(ValueError):
            assess(self.report, ["tests/other.yaml"])
        self.report["scenarios"].append(self.scenario)
        with self.assertRaises(ValueError):
            assess(self.report, self.files + ["tests/other.yaml"])

    def test_a_passing_title_cannot_hide_incomplete_work(self):
        for field, value in [("blocked", 1), ("failed", 1), ("passed", 0)]:
            scenario = {**self.scenario, field: value}
            with self.subTest(field=field), self.assertRaises(ValueError):
                assess({**self.report, "scenarios": [scenario]}, self.files)
        for field, value in [("blocked", 1), ("errors", 1), ("verdict", "incomplete")]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                assess({**self.report, field: value}, self.files)

    def test_missing_tests_do_not_remove_a_business_from_the_inventory(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            book = root / "sample"
            book.mkdir()
            (book / "playbook.yaml").touch()
            self.assertEqual(inventory(root), {"sample": []})
            (book / "tests").mkdir()
            (book / self.files[0]).touch()
            self.assertEqual(inventory(root), {"sample": self.files})
