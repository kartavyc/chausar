# Switchkar AC-051 through AC-060 on Mac

Source inspected at `65f0b4cc0`. Runtime evidence comes from the supplied bin124 CLI (reports 0.1.0) and ui119test web build. Neither artifact was rebuilt or independently tied to that commit. Fictional people, two businesses on one temporary engine, shifted IST clock, loopback providers only. No installed playbook. The walk uses the existing Careers Python harness and stand-ins. It makes owner calls over the same operation API as the app, with no database access.

“Observed” covers the named local behavior. “Partial” identifies an unverified condition or mismatch. File references in the last column are the corresponding `ac_NNN` tests in `crates/careers/tests`. Those Rust tests were inspected only. The UI column identifies the available surface, with exact browser coverage below.

| ID | Result and direct evidence | Operation and owner surface | Rust reference |
|---|---|---|---|
| AC-051 | Observed one bounce in 50 left sending on. Two paused it, raised one `sending` flag and left the second business unaffected. A scripted assistant could not reset it. The owner could. No separate blocked send was attempted. | `outreach.health`, `outreach.switch_on`, Outreach sending and Careers Today | writing.rs:407 |
| AC-052 | Observed two overdue people each kept one open flag with the same ID from hour 25 to 49. Shortlisting one cleared just that flag. | `careers.tick`, `careers.flags`, Today | people.rs:422 |
| AC-053 | Observed Exa HTTP 402, one credit alert, then Firecrawl supplied an address. The second lookup used the cache. Tested the fallback branch with the address in the page title. | `careers.contact_find`, Today alerts. No dedicated lookup control found. | limits.rs:193 |
| AC-054 | Observed a held notice after immediate 131049. One ops alert named news_ready and utility. Removing the cap and advancing 15 days left it held with no extra delivery. Rejected attempts are absent from the fixture’s sent list. | `careers.notices`, `careers.flags`, Messages and Today | limits.rs:143 |
| AC-055 | Observed early “too few” warning, then 1/30 (3%) versus 0/30 (0%), no winner, both owner settings unchanged. | `careers.openers_save`, `careers.owner_report`, Messages | limits.rs:239 |
| AC-056 | Partial. The app refused a buttonless template. Shortlist at 23:10 after three days waited through 08:29. Only the approved template went at 08:30. An immediate tap released one digest. A tap 15 days after accepting the role produced no digest within 12 seconds and no remaining notice for A. The ledger does not specify stale taps. | `careers.template_save`, `careers.shortlist_build`, Messages | limits.rs:48 |
| AC-057 | Partial. Still named on day 182, erased on day 183 and suppressed. The CV lines cleared, its fingerprint stayed and re-enrollment failed. Message erasure was not independently verified. Address-based `consent.history` returned an empty list afterward. Survival of anonymized consent cannot be established by that lookup. | `careers.tick`, `careers.candidate`, `suppression.check`, person detail | people.rs:437 |
| AC-058 | Partial. One run read A then logged a denial for B. Name, phone and ref each failed draft checks. A different business could change A’s approval mode and receive the full candidate, including phone. | `runs.calls`, `careers.text_check`, `careers.candidate_approvals`. Run history and employer drafts | people.rs:492 |
| AC-059 | Observed sequence approval of three emails using one coded answer. After the threaded reply the steps remained sent, cancelled, cancelled 15 days later. The fixture mailbox had one outgoing email to that recruiter. | `careers.approach_question`, `careers.approach_approve`, `outreach.get`, employer emails | writing.rs:386 |
| AC-060 | Partial. The same run read version 1 and was refused a write when version 2 took effect. Reading version 2 in that run then let the identical message reach the loopback phone without a rebuild. | `careers.policy_save`, `careers.policy`, `careers.write`, Messages → Rules for agents | limits.rs:297 |

## Reproduce from chausar-public

Use the existing dependency directory through a temporary symlink in a worktree without `ui/node_modules`. The verification script reports all failed checks and exits nonzero on a regression. The two independent existing suites can be run separately.

```sh
d=$(mktemp -d /tmp/sw51.XXXXXX)
b=/Users/kartavy/Main/chausar-public/target-parity-local/dec29/next
mkdir -p "$d"/{home,chausar,codex,tmp}
export CHAUSAR_BIN=$b/bin124/chausar CHAUSAR_UI=$b/ui119test
export CHAUSAR_HOME=$d/chausar CODEX_HOME=$d/codex TMPDIR=$d/tmp HOME=$d/home
export CHAUSAR_KEY=file NO_PROXY='*' PYTHONDONTWRITEBYTECODE=1
unset CHAUSAR_LIVE_CODEX_HOME CHAUSAR_URL
python3 -Bu scripts/verification/switchkar_51.py
python3 -Bu scripts/verification/switchkar_51.py --immediate
python3 -B crates/outreach/tests/engine/drive.py "$CHAUSAR_BIN"
(cd ui && ln -s /Users/kartavy/Main/chausar-public/ui/node_modules node_modules && (
  trap 'unlink node_modules' EXIT
  PLAYWRIGHT_BROWSERS_PATH=/Users/kartavy/Library/Caches/ms-playwright \
    node_modules/.bin/playwright test careers-words.spec.ts careers-employer-emails.spec.ts careers.spec.ts \
    --grep 'the owner writes|a changed employer email|Needs you recovers|a person is added' \
    --workers=1 --output="$d/pw"
))
```

The full walk recorded 30 checks passed and three failed (business isolation, delayed tap, policy rebuild). The focused `--immediate` walk skips the search and email batch and taps before accepting the role. It recorded 19 passed and two failed (isolation and policy). Both commands exit 1. The delayed check is an additional probe, separate from the specified morning delivery.

Five Playwright tests passed in Chromium. They covered keyboard editing of templates, openers and policy, a changed draft requiring a new yes, two consent recovery paths and the erasure preview. No native shell or Hindi run. The older Outreach walk stopped after one check. Its second `outreach.start` used different wording for an open sequence and got `conflict` instead of its expected original ID. It never reached the reply checks.

## Fix order

1. Scope the read and update in `crates/careers/src/candidates.rs:578` to the active business in the same transaction. With A’s ID selected in business B, `careers.candidate` returned `not_found` but `careers.candidate_approvals(level=sequence)` returned A’s details and changed A from each to sequence. Recheck both returned data and persisted state.
2. Resolve the policy contract. The ledger requires a rebuilt profile with a version and hash. The app contract describes rereading rules per run.
3. Decide what a tap on an already answered shortlist should show. Avoid silently dropping the request or resending stale content.
4. Check anonymized consent retention at the storage boundary and reconcile the older Outreach walk with the duplicate-draft contract. Preserve separate coverage for identical retries and conflicting wording.
