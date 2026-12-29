# Switchkar AC-041 through AC-050

30 December 2026, macOS, checkout `65f0b4cc0`. Used the supplied bin124 engine and ui119test assets. Their build revisions were not independently established. Playwright ran Chromium against the local engine, outside the native shell. No playbook installation, personal profiles, live providers or real transactions. All six commercial terms stayed unset in the independent test. The amount below is a fictional ledger entry.

**24 desktop tests passed. The independent script passed 31 checks and failed 10**, returning exit 1. Checks are individual assertions. “Observed” covers the indicated local scenario. “Partial” includes failures or an untested step. Operations below use the `careers.` prefix unless qualified.

| ID | Status | Registered path and observed owner or member outcome |
| --- | --- | --- |
| AC-041 | Observed | People → Interviews. `availability_set` and `interview_propose` asked when availability was unknown and kept only Tuesday out of two slots. `interview_schedule` rejected the uncovered time, blank ID and zero date. `calendar.events` was empty until `interview_confirm`, then showed one linked event at the agreed time. |
| AC-042 | Partial | `interview_cancel` removed credit and rejected stale confirmation. A new ID and invite-B restored one credit. `interview_attended` refused early attendance and later kept the total at one. Separate Change the time probe reused the identical Monday-only email for Tuesday via `interview_reschedule` and returned `scheduled`, `counts=true`. Used owner operations, no automatic parsing of recruiter dates. |
| AC-043 | Partial | Prepare them → `interview_prep` dropped an unknown ID, invented topic and explicit guarantee. `dossier_save` accepted `http-not-a-url`. A valid billing evidence ID let “led 500 engineers for a decade” through. The in-window WhatsApp notice arrived once but the live `page` had zero items. No out-of-window delivery claim. |
| AC-044 | Partial | `interview_outcome` rejected undated proof. A reported offer won the role, closed the case with reason offer, cancelled a draft and freed the contact for a previously blocked member. Numbers showed one reported, zero proven. The optional question appeared in `candidate`, but the page was no longer live, `page_link` refused after closure and no proof request reached WhatsApp. |
| AC-045 | Observed | Numbers → Weekly reports. `report` showed one email, one reply and only invite-B. Email proof matched the inbox message, loopback Gmail ID and confirmed `gmail.send` receipt. Reply proof referenced the sequence. Counts matched rows, with no fee or promise. Engagement UI separated the member's application from verified submissions and retained the report after restart. Report panel displays text, proof IDs were checked via operations. |
| AC-046 | Partial | Terms and Messages. `terms_say` returned neutral wording and three flags. `text_check` and `text_save` blocked English examples. With no owner terms, `text_save` accepted “हम ३० दिन में नौकरी की गारंटी देते हैं।” for shortlist notices. Removed immediately without delivery. |
| AC-047 | Observed | Payment records → Check with provider. `payment_check` left a screenshot claim, invented ID and manual payment unverified with one money flag. `money.summary` retained exactly INR 12,345 minor units against the same owner-attested ID. UI refused a viewer, short payment, wrong currency and replacement account. Matching loopback provider evidence confirmed once across restart. A reversal was visible. |
| AC-048 | Partial | `renewal_check` gave neutral wording and a new renewal flag. No notice, message or change to received funds across five simulated days. Terms has a renewal setting. No paid-period expiry trigger or direct renewal check control found in the Careers UI or job-search workflows. Only the explicit check was exercised. |
| AC-049 | Partial | Exact Gmail reply “How did you get my email? Stop contacting me” closed the role, suppressed the address, cancelled the approved follow-up, raised a Careers complaint and delivered one neutral notice. `outreach.classify_reply` returned `stop`. Sending → `outreach.health` showed zero complaints and a closed breaker. |
| AC-050 | Partial | Messages and Today. English WhatsApp complaint got exactly one owner-written holding sentence plus complaint and money flags. Hindi “मैं सेवा से खुश नहीं हूँ और अपने पैसे वापस चाहती हूँ।” reached the inbox with neither flag nor reply. `text_save` accepted “हम कल आपके पैसे वापस कर देंगे।” as holding text. Removed immediately without delivery. |

## Fix first

1. Block unapproved Hindi commitments and route Hindi complaints to the owner. Count the combined recruiter complaint and stop in the sending breaker while retaining suppression. Start with Careers `topics.rs`, `wording.rs`, `lint.rs` and Outreach `reply/classify.rs`.
2. In Careers `interviews.rs`, require fresh evidence on a move, validate source URLs and check claim content against confirmed facts. Make the actual prep available before announcing it. Give the member a narrow way to supply optional proof after closure without reopening the case.
3. Verify the expiry trigger with a paid-period fixture and expose report evidence from the owner panel. Leave all terms to the owner.

## Reproduce

After the [shared build](switchkar-01.md#build-for-all-six-switchkar-groups), run from the repository root. The Python 3.9 standard library script uses `crates/careers/tests/engine` fixtures. It starts the debug CLI on loopback, calls registered operations over HTTP, advances only its test clock and removes its homes. It does not build or seed the database. Existing Rust cases in `crates/careers/tests/applying.rs` (041–048), `writing.rs` (049) and `incoming.rs` (050) were inspected only.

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
  (cd ui && node_modules/.bin/playwright test --workers=1 --trace=off --output="$d/results" \
    careers-interview-calendar.spec.ts careers-payments.spec.ts careers-words.spec.ts \
    careers-engagement.spec.ts careers-numbers.spec.ts careers.spec.ts) || rc=1
  python3 -IBu scripts/verification/switchkar_41.py || rc=1
  exit "$rc"
)
```
