# Desktop feature comparison


Use `python3 scripts/desktop-comparison.py` from the repository root to check the evidence paths and see counts. The review covers the entries in [the OpenBot inventory](../../ledger/openbot-parity.json) and a selection of Rakazo capabilities. It does not measure the fraction of either product Chausar can replace. The upstream revisions, findings and local evidence are in [the review](../../ledger/status/desktop-comparison.json).

- Use `--status missing` to see where reviewers could find no equivalent.
- Use `--status partial` to see which tasks have limits or require different steps.
- Use `--status unverified` for unsettled comparisons. Use `--status deferred` for mobile work.
- Use `--tests` to list files backing rows marked tested. This label identifies local test coverage. It does not imply a live account, a successful release run, hosted access or support on every platform.
- Use `--json` for the combined records and the reference paths used to make a release report.

When updating a finding, include the exact remaining limit and a local file where another reviewer can verify it. To mark a row tested, run the affected test and review the expected outcome against the pinned source. The checker rejects missing files, duplicate identifiers and tested rows without test paths. It cannot tell whether an assertion still proves the desired behaviour. Run the checks again on the build under review. Keep release results alongside that build.

