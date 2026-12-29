# Switchkar AC-001 through AC-010

Mac, source base `65f0b4cc0`, supplied CLI bin124 and UI ui119test. The CLI served local workspaces without a playbook. Chromium ran the built UI with one worker. The runs used fictional records, an isolated clock, signed loopback WhatsApp events and a scripted local model. No live delivery, native shell or Hindi checks. The source and supplied builds were not independently matched.

**10 of 13 engine tests and 4 of 6 UI tests passed.** The five failures below remain assertions. Observed means the local scenario ran. Partial means a step failed or a material part remains unverified. The operation names below use the `careers.` prefix unless qualified. Each ID maps to `test_NNN_*` in [the engine checks](../../scripts/verification/switchkar_01.py).

| ID | Result | Evidence and limits |
| --- | --- | --- |
| AC-001 | Observed | `lead_submit` and `leads` returned identical thanks and one updated Asha across phone formats. Five ordered forms persisted. Sixth attempt from the same origin was rate limited. The test supplied the origin and did not time the reset. |
| AC-002 | Observed | Unchecked adult confirmation returned an 18+ error. No lead, submission, matching event or `consent.history` entry. Both intake checks start at the operation. No public form was exercised. |
| AC-003 | Partial | New form flagged once, pick refused, no WhatsApp output. The model saw “Withheld” inside an outside-data marker. **After pick**, resubmitting the same phone exposed the full instruction in the model's `leads` result with `flagged: null`. |
| AC-004 | Observed | Ravi's inbound fee question raised one money flag. `faq_save` refused price, trial and guarantee. `enquiry_reply` refused an unknown FAQ, then delivered only the approved words and “A team member will explain this to you directly.” UI checked wording and undecided terms. |
| AC-005 | Partial | `lead_score` returned Meera A/10 and Kabir C/0 with no sends. Agent pick unavailable, manual pick succeeded once. Wrong workspace, changed answers and both [Sign-ups UI checks](../../ui/tests/e2e/switchkar-01.spec.ts) failed. |
| AC-006 | Observed | `template_save`, `lead_pick` and `tick` produced one invite by hour 47, one reminder by hour 49, closure for “no reply to the invitation” and suppression by hour 98. Both deliveries used the fixture's approved template. |
| AC-007 | Partial | Diya's inbound STOP closed the case, cleared consent and dropped a pending night-time nudge. `write` and stale opt-in refused. No morning send and `suppression.check` still true after erase. Separate employer sequences and multi-item digests remain unverified. |
| AC-008 | Observed | Wrong number stayed blocked. Neel's case remained open after 72 hours. `strangers` and flags hid phone digits. Agent mapping unavailable. Owner `stranger_is` changed the number without granting consent, replay refused. UI also matched and dismissed unknown senders. |
| AC-009 | Observed | `tick` copied Isha's exact WhatsApp service evidence time. The second case stayed unconsented and `write` was refused. Both cases raised consent flags. Only this test seeded a fault in temporary SQLite, clearing one timestamp and putting an unevidenced case past invitation. |
| AC-010 | Observed | `files.write`, `cv_add` and chat evidence produced CV and 60-day chat lines with Looks right / Edit. Qualified assent did not advance. A changed card rejected stale approval. Typed “looks right” on the fresh card advanced to onboarded. UI separately confirmed the card. |

## Fix first

1. **Workspace isolation** — An owner viewing empty workspace B passed workspace A's lead ID to `lead_pick`. B gained one candidate and A's lead became picked. Scope the lookup and transition to the active workspace in `crates/careers/src/leads.rs`. Check `lead_clear` too. This test used one owner across two workspaces.
2. **Resubmission safety** — Screen updated forms in every lead state before exposing answers to agents. Preserve the existing candidate and hold suspicious revisions for review. Invalidate scoring when the answers change. An empty replacement followed by scoring retained A/10 and all five old reasons instead of C/0.
3. **Owner selection** — In `ui/src/features/careers/people.tsx`, Meera's row showed Analyst, Score A and Take on but omitted “Answers filled in: 5” and the other reasons. Show the breakdown alongside role details. On a fresh unscored row, Take on produced zero candidates. Direct pick returned `not_allowed_now` (“Just signed up”). Provide scoring before offering selection even without a playbook.

## Reproduce

Run from a clean assigned checkout of chausar-public with the supplied builds, cached Chromium and no existing ui/node_modules. Each failing suite exits nonzero. The shell below runs both. The Python checks reuse the repository's `crates/careers/tests/engine/engine.py` fixture without its build function. Existing Rust references are `crates/careers/tests/people.rs` and `incoming.rs` (004 and 008). No Rust builds or tests ran.

```sh
(
  p="$HOME/Main/chausar-public"
  b="$p/target-parity-local/dec29/next"
  d=$(mktemp -d /tmp/swk01.XXXXXX) || exit 1
  trap 'rm -rf "$d"' EXIT
  mkdir "$d/home" "$d/tmp" "$d/app" "$d/codex"
  isolated() {
    env -i PATH="$PATH" HOME="$d/home" TMPDIR="$d/tmp" CHAUSAR_HOME="$d/app" \
      CODEX_HOME="$d/codex" CHAUSAR_KEY=file CHAUSAR_BIN="$b/bin124/chausar" \
      CHAUSAR_UI="$b/ui119test" PLAYWRIGHT_BROWSERS_PATH="$HOME/Library/Caches/ms-playwright" "$@"
  }
  rc=0
  isolated /usr/bin/python3 -IB -W default::DeprecationWarning scripts/verification/switchkar_01.py -v || rc=1
  cd ui || exit 1
  test ! -e node_modules && ln -s "$p/ui/node_modules" node_modules || exit 1
  trap 'unlink node_modules; rm -rf "$d"' EXIT
  isolated node_modules/.bin/playwright test careers.spec.ts careers-words.spec.ts \
    --workers=1 --trace=off --output="$d/out" -g 'unknown number|profile card|owner writes what people|terms start undecided' || rc=1
  isolated node_modules/.bin/playwright test switchkar-01.spec.ts --workers=1 --trace=off --output="$d/out" || rc=1
  exit "$rc"
)
```
