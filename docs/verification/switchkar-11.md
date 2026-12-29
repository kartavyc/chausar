# Switchkar AC-011 through AC-020

Mac checkout `65f0b4cc0`, supplied CLI `bin124` and UI `ui119test`. The [independent checks](../../scripts/verification/switchkar_11.py) ran against the CLI's owner operation endpoint in fresh business workspaces. Nine of eleven tests passed. Three assertions failed across two tests. All three selected Playwright tests passed. No external accounts, delivery, application submission or live sites were involved.

The table records the original run. The follow-up patch adds a twelfth CLI case for an already approved handoff and Rust cases in `crates/careers/tests/preference_changes.rs` for restored cities and unrelated evidence with the same figure. These need the rebuilt engine.

## Findings on the original build

1. **AC-015**. After an accepted Bengaluru role has a prepared application, recording “I now accept Pune only” flags the conflict in `candidate_preferences.audit`. The member page still offers “Approve exactly this” and `application_approve` accepts the original fingerprint, reaching `handed_over`. Recheck current preferences before offering or accepting approval. Hold conflicting work until the member resolves it. The controls for an unanswered role already work.
2. **AC-013**. After the member retracts “Led a team of 40”, `text_check` for an employer returns `ok=true`, `unknown_number`, `blocks=false`. Preserve the rejection when checking the same claim and block reuse until reconfirmed. The document path already refuses both the old export and a fresh draft.
3. **Owner workflow**. Surface CV intake, exclusions, level preferences and employer exceptions in the existing Job search views. Confirm the scheduled board run and the employer-site fallback through the public operations. Add a positioning check that exercises a complete narrative.

## Evidence

Observed means the stated outcome ran locally. Partial identifies the unverified or failing part. Operation names below use the `careers.` prefix unless qualified. Each row has a corresponding `test_NNN` in the script. The two stale-work checks extend the original scenarios.

| ID | Result | Operations, owner outcome and limits |
| --- | --- | --- |
| AC-011 | Observed locally | `files.write → cv_add → candidate / page`. A locked PDF and an image-only JPEG each produced a named, one-sentence replacement request visible on the member page. Neither created a CV statement or claim. No outbound delivery tested. |
| AC-012 | Observed locally | Repeated `cv_add` reused the statement. A scripted read-only agent called `statements` via `agents.ask`. Its tool result wrapped the instruction in `<outside>`. One injection flag, no documents, approval requests or external receipts. |
| AC-013 | Partial, failure | `evidence_add` rejected 400 against 40 and another member’s source. A stale `profile_answer` failed. `document_draft` and `text_check` blocked 40 until confirmation. Retraction via `evidence_settle` stopped `document_file` but allowed employer wording as described above. |
| AC-014 | Partial | `candidate_prefer(not_this) → match` excluded the property portal before any grading request. `role_interested` and `shortlist_build` refused it. No entry in full shortlist or member page. Separate board and suggestion views unverified. |
| AC-015 | Partial, failure | A dated ten-day-old answer lost to Pune only. History kept the old quote and end reason. Inference and replay lost. A shown row disappeared, stale acceptance failed and the next shortlist showed Pune. The audit warned about an unrecorded update and an accepted conflict. Prepared work remained actionable. |
| AC-016 | Partial | `profile_card / document_draft` accepted a confirmed supplier-contract skill and rejected an invented product manager title and unconfirmed launch. No dedicated positioning step found or complete generated transition narrative demonstrated. |
| AC-017 | Partial | `sources_add / sources_sweep` read the loopback Greenhouse endpoint with `content=true`. Two dated roles survived an incomplete response. A complete feed closed the missing one. HTTP 503 increased errors and failing coverage without losing the remaining role. Recovery cleared failing coverage. Manual sweeps only, 06:00 trigger unverified. |
| AC-018 | Partial | A loopback careers page returned the saved human check. `sources` showed exactly seven days, `sources_coverage` counted one blocked source and a repeat sweep made no request. No Workday tenant or post-pause fallback exercised. |
| AC-019 | Observed locally | `signal_add` removed Orbit Labs from an existing member page at 30 days and blocked a new shortlist. Separate 89-day and 91-day signals returned avoided and clear respectively. Owner `company_allow` restored Orbit. Non-owner override denial unverified. |
| AC-020 | Observed locally | `candidate_prefer(levels) / match / shortlist_build` let a director role reach grading and the list for a senior candidate. VP was rejected for level, absent from grading requests and the member page. |

## Interface and prior tests

Under `ui/src/features/careers/`, `intake.tsx` offers achievements, job titles, cities and employer details. `profile.tsx` confirms claims. `person-parts.tsx` shows current preferences, audit concerns and jobs. `matching.tsx` and `shortlist.tsx` handle grading, documents and decisions. `today.tsx` lists flags. `jobs.tsx` shows coverage and retry dates. No direct CV import, sector or level entry, signal entry or override control was found there. This inventory is from source inspection.

The three browser cases in `ui/tests/e2e/careers.spec.ts` exercised profile sources and confirmation, declining a shortlist role with a reason, and a changed job posting requiring another application review. The last case changes the vacancy itself. The independent test changes the member’s preference instead.

Existing named Rust cases under `crates/careers/tests/` were inspected only. `people.rs` covers 011–013 and 015, `matching.rs` covers 014 and 019–020, `applying.rs` covers 016 and `sourcing.rs` covers 017–018. The latter seeds the fallback URL directly in storage. No Cargo commands ran.

## Reproduce

From the repository root on the supplied Mac, run the following in zsh with no existing `ui/node_modules`. The Python suite uses the standard library and invokes system Swift with Core Graphics for two in-memory CV inputs. The model and board fixtures listen only on loopback. The script checks that the debug board override works before registering Greenhouse. The Python command exits 1 while the three assertions above fail.

```zsh
(
base=/Users/kartavy/Main/chausar-public/target-parity-local/dec29/next
export CHAUSAR_BIN="$base/bin124/chausar" CHAUSAR_UI="$base/ui119test"
d=$(mktemp -d /tmp/sw11.XXXXXX) || exit 1
trap 'rm -rf "$d"' EXIT
mkdir "$d"/{home,codex,tmp}
export CHAUSAR_HOME="$d/home" CODEX_HOME="$d/codex" TMPDIR="$d/tmp"
suite=0
python3 -IB scripts/verification/switchkar_11.py -v || suite=$?

cd ui || exit 1
[[ ! -e node_modules && ! -L node_modules ]] || exit 1
ln -s /Users/kartavy/Main/chausar-public/ui/node_modules node_modules || exit 1
trap 'unlink node_modules; rm -rf "$d"' EXIT
env -i PATH="$PATH" HOME="$d" PLAYWRIGHT_BROWSERS_PATH=/Users/kartavy/Library/Caches/ms-playwright CHAUSAR_BIN="$CHAUSAR_BIN" CHAUSAR_UI="$CHAUSAR_UI" CHAUSAR_HOME="$CHAUSAR_HOME" CODEX_HOME="$CODEX_HOME" TMPDIR="$TMPDIR" node_modules/.bin/playwright test tests/e2e/careers.spec.ts -g 'their profile card|a shortlist is put|a vacancy source' --workers=1 --output="$d/results" --trace=off || exit 1
exit "$suite"
)
```
