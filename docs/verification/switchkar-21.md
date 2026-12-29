# Switchkar AC-021 to AC-030 on Mac

Checked the public checkout at `65f0b4cc0` with the supplied bin124 CLI and ui119test bundle. The [Playwright cases](../../ui/tests/e2e/switchkar-21.spec.ts) call the running engine and use Chromium for owner and member screens. Each case starts with a fresh home. All people, model replies, mailboxes, 410 responses and employer receipts are local fixtures. No native app, live account or employer login was used. The binaries were supplied separately and were not rebuilt.

The follow-up patch adds the cover note and an additional AC-029 case for a changed file. It awaits verification with a rebuilt CLI and UI. The results below describe the original build.

Seven distinct existing cases passed. The second command also reruns the ranking case. At the time of this check the new suite had eleven cases, including two for AC-024. Ten passed and AC-029 failed on the missing cover note. “Observed” covers the tested behavior only. “Partial” identifies a missing outcome or one that the local checks could not establish. Operation names below use the `careers.` prefix unless given in full.

| ID | Result | Evidence from the running build |
| --- | --- | --- |
| AC-021 | Observed | `role_add` accepted an abbreviated title and two LinkedIn URLs with one numeric ID. `roles` and `role` returned one job with three sightings. Jobs showed the Greenhouse link. A second requisition stayed separate. |
| AC-022 | Partial | At age 40 days, `tick` left the HTTP check due. Explicit `roles_recheck` got a 410, left the role stale and ignored an immediate retry. Two hours later a second 410 closed it. Both opportunities closed. `jobs.list` showed one closure job for the shown candidate only. Automatic rechecks and notice delivery remain unverified. |
| AC-023 | Observed | `role_interested`, `employer_watch`, `match` and `shortlist_build` gave the same order on `page`. The selected stretch came first, followed by a watched strong role, two strong roles newest first, a tier-one good match and a stretch. The sixth role tests watch tier within a grade. |
| AC-024 | Partial | `match` excluded Zenith. `role_interested` refused it. `approach_start` explained the block for both Zenith and its HR subdomain. The owner saw the refusal in the employer email dialog. After coded approval, `employer_set` stopped a pending email to a newly joined company. The local mailbox stayed empty. The member’s own view of the explanation remains unverified. |
| AC-025 | Observed | With employment unanswered, profile confirmation and matching worked. Two `approach_start` attempts were blocked. `candidate` and `page` showed one employment question. A subsequent match graded a new role. |
| AC-026 | Observed | In Jobs on the person’s screen, the owner recorded Wrong level via `shortlist_answer`. Two refreshes excluded both the original posting with a tracking URL and a similar senior role. Undo restored the original posting key and the second job became eligible for matching. |
| AC-027 | Observed | `document_draft` rejected an invented team size. `application_prepare` refused the rejected CV and a valid CV for another role. Re-rendering the same CV as Markdown changed its hash and blocked approval. A new version cleared approval and the old fingerprint was refused. Existing UI tests also invalidated a yes after checklist and vacancy changes. |
| AC-028 | Observed | With the guarantee unset, `document_draft` returned the exact promise on line 2, its reason and rejected status. `document_file` refused to make a file. This exercised the author operation. The owner’s preparation form builds a CV only. |
| AC-029 | Partial, failing | The private page showed “Dear hiring team,” before approval. The single Apply item retained the job link and “Notice period: 60 days” but lost the cover note. Only the member’s I applied action changed the count to one reported, zero confirmed. No submission receipt appeared. |
| AC-030 | Observed | `site_allow` for a different board did not authorize `application_submit`. Owner and scripted agent both got a site-specific refusal. The run’s messages retained the refusal. No submission receipt appeared. The existing local bridge test separately confirmed one approved submission with a matching stored receipt. |

## Reproduce

After the [shared build](switchkar-01.md#build-for-all-six-switchkar-groups), run from the repository root. The last command returned nonzero on the original build.

```sh
(
  set -eu
  export CHAUSAR_BIN="$PWD/target/debug/chausar" CHAUSAR_UI="$PWD/ui/dist"
  export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$PWD/ui/node_modules/.cache/ms-playwright}"
  d=$(mktemp -d /tmp/chausar-check.XXXXXX)
  trap 'rm -rf "$d"' EXIT
  export HOME="$d/home" TMPDIR="$d/tmp" CHAUSAR_HOME="$d/app" CODEX_HOME="$d/codex"
  mkdir -p "$HOME" "$TMPDIR" "$CHAUSAR_HOME" "$CODEX_HOME"
  export CHAUSAR_KEY=file NO_PROXY=127.0.0.1,localhost
  unset CHAUSAR_LIVE_CODEX_HOME CHAUSAR_URL CHAUSAR_TEST_RELEASE CHAUSAR_TEST_ENGINE CHAUSAR_E2E_PORT
  rc=0
  cd ui
  node_modules/.bin/playwright test --workers=1 --trace=off --output="$d/careers" \
    careers.spec.ts careers-application-bridge.spec.ts careers-engagement.spec.ts \
    -g 'exactly the application|vacancy source|shortlist|as their word|send the reviewed application|one job search' || rc=1
  node_modules/.bin/playwright test --workers=1 --trace=off --output="$d/ranking" \
    switchkar-21.spec.ts careers-employer-emails.spec.ts \
    -g 'AC-023|each person sees their own employer emails' --timeout=70000 || rc=1
  node_modules/.bin/playwright test --workers=1 --trace=off --output="$d/results" \
    switchkar-21.spec.ts --timeout=60000 || rc=1
  exit "$rc"
)
```

## Fix first

1. Keep the approved cover note in [the handed-over page item](../../crates/careers/src/page/application.rs). Use the version accepted by the member. Show the checklist before approval too. Retain the distinction between reported and confirmed.
2. Schedule the non-board [vacancy recheck](../../crates/careers/src/sources/mod.rs#L473). The [careers clock](../../crates/careers/src/lib.rs#L108) ages roles and schedules source reads. No automatic caller of `roles_recheck` was found. Test unattended closure and delivery to the single intended member.
3. Show the employer exclusion reason on the member’s page. Surface interest, watch tier and per-site permission in the existing Job search screens. No dedicated controls for those three operations were found in the React feature. Add cover-note review to [Prepare an application](../../ui/src/features/careers/matching.tsx#L135).

The [module registry](../../crates/careers/src/lib.rs#L194) connects the operations. Related Rust cases are in [sourcing](../../crates/careers/tests/sourcing.rs), [matching](../../crates/careers/tests/matching.rs), [writing](../../crates/careers/tests/writing.rs), [applying](../../crates/careers/tests/applying.rs) and [submission_bridge](../../crates/careers/tests/submission_bridge.rs). These were inspected only. No Cargo commands or regeneration were run.
