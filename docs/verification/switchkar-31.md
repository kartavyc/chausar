# Switchkar AC-031 through AC-040

Mac, chausar-public `65f0b4cc0`, supplied bin124 and ui119test. Ran the real CLI server with fictional candidates, disposable homes, the bundled test harness's local model stand-in and loopback SMTP/IMAP. The new spec uses registered operations and the Outreach screen, with debug clock shifts on restart. No database edits in that spec. No live Gmail, WhatsApp or production profiles. Observed means the stated outcome was exercised locally. Partial includes untested boundaries and reproduced failures.

| ID | Result | Operation, interface and observed evidence |
| --- | --- | --- |
| AC-031 | Partial | Outreach showed both settlement choices after a lost SMTP acknowledgement. One accepted copy, one attempt after restart. The step had a receipt but null message ID. No automatic Sent search before the prompt. Manual `inbox.check_sent` rejected a stale version and an empty search, then verified the exact header and confirmed the receipt. `outreach.get` still showed uncertain after 7 seconds. A contrary `outreach.settle` then returned it to draft and cleared the receipt link. No automatic duplicate observed. Separate application bridge tests recovered by status alone. |
| AC-032 | Observed | Job search employer email via `careers.approach_approve`. Approved at +4 minutes, scheduled for exactly +10, one SMTP copy at +10 and after another restart. |
| AC-033 | Observed | `outreach.revise` returned the approved email to draft. Old answer and direct release of the edited text refused. Only the new coded yes delivered revised words. Employer review UI cleared the old code. |
| AC-034 | Observed | Do not contact via `suppression.add` stopped an approved email. `suppression.check` retained the reason, matched a subdomain and excluded a lookalike. Second candidate's `careers.approach_start` refusal omitted the source. Owner list metadata remains visible. |
| AC-035 | Observed | Existing careers-words test delivered a new colleague thread to Needs you. Both roles stayed working until the owner chose one through `careers.replies_unplaced` and `careers.reply_is`. Only that role became replied. No external forwarding channel connected. |
| AC-036 | Partial | `outreach.replies` classified both as reply with ordinary Re subject and no auto header. The Rust case supplies an automatic marker. The role stayed replied with one candidate-specific task. |
| AC-037 | Partial | `careers.conflict_ask` rejected invented employer words, returned both real quotes in an open question and blocked a new employer draft. Both sources used email. Concierge detection, WhatsApp and member page delivery unverified. |
| AC-038 | Partial | Outreach approval queue via `outreach.prepared` showed zero Thursday and one Friday after two ticks for Monday's send. The second draft still needed approval. An ingested IMAP reply cancelled the approved follow-up, with one copy after eight days. A live Gmail thread recheck at dispatch remains unverified. |
| AC-039 | Partial | Three approved emails, repeat approach refused. Five working days later `careers.tick` produced one second-contact to-do across repeated ticks. `careers.opportunity` was resting at day 59 and eligible at day 60. In a separate run, `outreach.revise` appended a fourth email and coded approval succeeded. It remained approved after 7 seconds. Fourth delivery unproven. |
| AC-040 | Partial | Job search Pause via `careers.candidate_pause` cancelled both steps, reset the application, raised a pause flag, blocked new mail and left no deadlines or tasks after 12 days. Old evidence refused. `careers.candidate_resume` accepted “Do not resume. I still want everything paused.” and returned running. Explicit `careers.candidate_opt_out` closed the case and suppressed phone and email, leaving the recruiter unaffected. Automatic recognition unverified. |

## Reproduce

From chausar-public with the existing UI dependencies available at ui/node_modules. The 19 existing tests passed. The Gmail screen suite intercepts RPC and only establishes UI behavior. Rust cases in crates/careers/tests/{writing,incoming,people}.rs were inspected only. The new spec had 7 passing and 4 failing tests in focused groups (AC-031, 036, 039 and 040). Run all groups together with the second command below. Failing assertions are intentional regression evidence.

```sh
cd ui
(
set -eu
d=$(mktemp -d /tmp/sk31.XXXXXXXX)
trap 'rm -rf "$d"' EXIT
mkdir "$d"/{home,app,codex,tmp}
base=/Users/kartavy/Main/chausar-public/target-parity-local/dec29/next
verify_switchkar() {
  env -i PATH="$PATH" HOME="$d/home" TMPDIR="$d/tmp" CHAUSAR_HOME="$d/app" CODEX_HOME="$d/codex" \
    CHAUSAR_KEY=file CHAUSAR_BIN="$base/bin124/chausar" CHAUSAR_UI="$base/ui119test" \
    PLAYWRIGHT_BROWSERS_PATH=/Users/kartavy/Library/Caches/ms-playwright \
    node node_modules/@playwright/test/cli.js test --workers=1 --trace=off --output="$d/results" "$@"
}
verify_switchkar careers-application-bridge.spec.ts careers-employer-emails.spec.ts careers-words.spec.ts gmail-sent.spec.ts approval-recovery.spec.ts
verify_switchkar switchkar-31.spec.ts
)
```

## Fix order

1. **AC-031** Carry the inbox message ID through uncertain delivery, reconcile the original account and receipt before prompting, and reject any contrary decision once confirmed. Keep the single-attempt invariant.
2. **AC-039** Apply the three-email cap when editing, approving and dispatching employer sequences.
3. **AC-040** Require an explicit later request to restart. Keep the case paused for refusals and ambiguous messages.
4. **AC-036** Check the standalone absence phrase separately from a genuine answer mentioning absence. Test both with and without an automatic header.
5. **AC-038 and AC-037** Exercise a reply present only in the provider thread and a cross-channel conflict with member-visible resolution in local fixtures.
