# Desktop feature comparison

Use `python3 scripts/desktop-comparison.py` from the repository root to check the evidence paths and see counts. The review covers the entries in [the OpenBot inventory](../../ledger/openbot-parity.json) and a selection of Rakazo capabilities. It does not measure the fraction of either product Chausar can replace. The upstream revisions, findings and local evidence are in [the review](../../ledger/status/desktop-comparison.json).

The [OpenBot review](openbot-delta.md) and [Rakazo review](rakazo-delta.md) describe the additional checks, exact revisions and scope of each comparison. Use the [reference map](feature-sources.md) to find the corresponding desktop workflows. A source review adds a question to test. It does not demonstrate the product can finish that task.

## Recent desktop changes to check

The inventory keeps its original reference points so a reviewer can reproduce earlier findings. The additional source review below uses [OpenBot](https://github.com/openbot-hub/openbot/tree/9747bd5086ee9031f26acf0dac89474c68a6b0fd), [Rakazo](https://github.com/elie222/rakazo/tree/e15b826175fff4ea7e8c34241916678dbdb392a4) and [T3 Code](https://github.com/pingdotgg/t3code/tree/8fb9f6273b833ca7644292281049bc3e554ec811). Each comparison identifies a specific behaviour to check. A similar screen alone does not qualify as tested.

| Source change | What to try in Chausar | Where to check it |
| --- | --- | --- |
| OpenBot [shows a resumed task](https://github.com/openbot-hub/openbot/commit/caeb0a042b9d180f2db20e1252fcd0b18bc37967) and [explains why work stopped](https://github.com/openbot-hub/openbot/commit/7ee7456734445d215a4dd8e4836e1f80bb23be60) | Leave the conversation. Return from the task status, see the dependency and read the result without losing a separate draft. Check another member still has their own unread result. | [Task tests](../../ui/tests/e2e/chat-jobs.spec.ts) and [two people](../../ui/tests/e2e/two-people.spec.ts) |
| Rakazo [lets the owner choose a primary bot and limit suggestions](https://github.com/elie222/rakazo/commit/7a3d82b1e9e7ec41a0dd08809391e29720f6e14a) | Set a limit, snooze, reopen Home and change the agent. Confirm that a shown suggestion uses a slot even after dismissal. Confirm a prepared request still requires a deliberate send. | [Daily limits](../../crates/business/tests/initiative.rs) and [Home](../../ui/tests/e2e/home-primary.spec.ts) |
| T3 Code [preserves the order of slow uploads](https://github.com/pingdotgg/t3code/commit/8fb9f6273b833ca7644292281049bc3e554ec811) | Drop into two visible panes, let the last file finish first, then hide one pane. Check each conversation for its own files in order. The simulated drop cannot verify Finder. | [Two panes](../../ui/tests/e2e/desktop-drop.spec.ts) |
| Rakazo [tracks prior attempts](https://github.com/elie222/rakazo/commit/e15b826175fff4ea7e8c34241916678dbdb392a4) and T3 Code [preserves the user’s instructions](https://github.com/pingdotgg/t3code/commit/78d78dc924cd083e0953d2847075b0d6c2bb1c1a) | Quote a reviewed excerpt when handing off the work. Try a stale quote and check the original task still has its author, instructions and evidence. | [Task handoff](../../ui/tests/e2e/task-handoff.spec.ts) |
| Rakazo [brings pending approvals to dashboards](https://github.com/elie222/rakazo/commit/875e17ed94f76c9df23b06a4867a59486ee6e0a0) | Review one decision and resolve another in a second window. Check that presentation, copying and export keep these requests private. | [Pending decisions](../../ui/tests/e2e/dashboard-decisions.spec.ts) |

## Reading the inventory

- Run `python3 scripts/desktop-comparison.py --project OpenBot --by-area` to compare local evidence by feature area. Every feature contributes to exactly one column before the total. A partial feature can range from a working local flow with one missing case to an early implementation.
- Run `python3 scripts/desktop-comparison.py --priority 1` for the highest-priority OpenBot totals. Add `--status partial`, `--status deferred`, `--status unverified` or `--status missing` to list each kind of unfinished work. The priority numbers belong to the OpenBot inventory. Rakazo has a separate list without priority ratings.

- Use `--status missing` to see where reviewers could find no equivalent.
- Use `--status partial` to see which tasks have limits or require different steps.
- Use `--status unverified` for unsettled comparisons. Use `--status deferred` for mobile work.
- Use `--tests` to list files backing rows marked tested. This label identifies local test coverage. It does not imply a live account, a successful release run, hosted access or support on every platform.
- Use `--json` for the combined records and the reference paths used to make a release report.

When updating a finding, include the exact remaining limit and a local file where another reviewer can verify it. To mark a row tested, run the affected test and review the expected outcome against the pinned source. The checker rejects missing files, duplicate identifiers and tested rows without test paths. It cannot tell whether an assertion still proves the desired behaviour. Run the checks again on the build under review. Keep release results alongside that build.

