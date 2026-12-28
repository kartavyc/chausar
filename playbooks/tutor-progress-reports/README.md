# Tutor progress reports

Prepare private English progress reports for one learner, one subject and one completed calendar month. The educator verifies attendance, observations and any scores, then approves the exact wording and the guardian permission used for handoff. The centre shares the copy through its existing private route and records the receipt.

## Set up one centre

1. Preview the playbook in the Market. Review the workflow permissions, the adult-enquiry mailbox setting, the agreed per-report fee and accountant-confirmed tax treatment. Install in a private workspace limited to people authorized to see that centre’s learner information. Keep the dashboard private and use the workspace’s authorized device, backup and retention settings.
2. Keep the optional enquiry routine paused until you have checked the adult buyer mailbox. On an invited adult enquiry, save the original invitation, render the reply and approve the exact text in Outreach. Use only invented material in the sales discussion and rehearsal.
3. Create the paying Organisation and the Tutor report enquiry. Record the signed quote, the named educator’s directory code and the centre’s routing and retention plan reference. Move the enquiry through Quoted to Commissioned. Ask the centre to agree how to handle source corrections, withdrawals and missed periods before the first batch.
4. Create one Learner subject register with a stable roster-and-subject key, the centre, buyer, approved given name and subject. Use plain names and subject words in the report. Keep contact details and unrelated family information in the centre’s authorized directory.
5. Create a Guardian reporting permission for that exact learner-subject register. Use the role Guardian, an opaque code for one actual recipient in the centre’s private directory, one authorized portal or verified private email route, the dated authority and permission reference, and the last covered date. Check the listed authority and the specific destination before moving it from Pending to Authorized. Use separate records for siblings, even with a shared guardian.

## Record the month's evidence

Create one Tutor report edition with an opaque title, the exact learner, current guardian permission, billing organisation, reporting month as `YYYY-MM`, a handoff deadline after month-end and edition `1`. Keep the evidence files with the centre. Enter the verified register as JSON. The example uses invented source references and a missed assessment.

```json
{
  "learner_key": "LEARN-RATIOS-A",
  "reviewer": "EDU-MATH-A",
  "verification_ref": "REVIEW-NOV-A",
  "verified_on": "2026-12-01",
  "timetable_ref": "TIMETABLE-NOV-A",
  "scheduled_count": 2,
  "lessons": [
    {"key": "LESSON-A", "source": "ATT-ROW-A", "date": "2026-11-11", "status": "attended"},
    {"key": "LESSON-B", "source": "ATT-ROW-B", "date": "2026-11-18", "status": "missed"}
  ],
  "observation": {
    "lesson_key": "LESSON-A",
    "source": "TUTOR-NOTE-A",
    "skill": "matching ratios",
    "seen": "The learner drew matching groups and needed a prompt to explain them.",
    "practice": "Draw matching groups and explain why the quantities stay in proportion."
  },
  "assessment": {"status": "missed", "source": "TEST-REGISTER-B", "lesson_key": "LESSON-B"}
}
```

- Match the register’s learner key and reviewer to the centre’s assignments. Every scheduled lesson gets a unique lesson key, source locator and date with the status `attended`, `missed` or `cancelled`. Give a replacement lesson its own entry if it occurred. Reconcile the count to the signed timetable.
- Tie the observation and practice task to a dated attended lesson. The educator should be able to find the observation in their notes and ensure it describes this learner alone. Enter short phrases and sentences in plain text. The playbook holds an attendance-only month without an attended observation.
- For no scheduled assessment, use `{"status":"not_scheduled","source":"REVIEWED-RECORD"}`. If an assessment was missed, keep the missed lesson key and leave the score empty. If a result cannot yet be verified, keep the draft on hold.
- For a scored assessment, set `status` to `scored` and add `current` with the attended `lesson_key`, exact `date`, source locator `source`, `skill_code`, assessment `family`, `form` and `rubric`, `support` (`independent`, `prompted` or `accommodated`), a `conditions` code and the integer `earned` and `maximum` points. Zero is valid when the source recorded zero.
- To compare an earlier score, supply `previous` with a verified source and the same fields apart from `lesson_key`, plus an educator-checked `equivalence_ref` on the assessment. Use distinct forms for the same skill, assessment family, scoring scale and method, and the same support and conditions. Change the condition or rubric code whenever its meaning changes. A different method leaves only the current score and a comparison caveat in the report.
- Keep source and directory references opaque, using letters, numbers, periods, underscores or hyphens. Use only the approved given name, subject, observation and practice wording in learner-facing prose.

## Review, release and log the exact copy

1. In **Prepare and release a tutor report**, use the edition’s record ID and action `preview`. The result contains the proposed subject and body. The educator compares that wording to the verified evidence and the intended guardian’s permission. Record the educator’s dated approval of the exact copy and route in the centre’s controlled records.
2. Run action `review` with the exact approval reference. The decision displays the report, guardian route and educator codes. Confirm only if they match the independent evidence. The workflow stores the exact subject and body with the source and permission versions.
3. Run action `release` immediately before transfer. Recheck the actual beneficiary, recipient and destination in the centre’s directory at handoff, especially if anyone has withdrawn or changed permission while the report was open. Use the family copy returned by this action. When the centre formats the copy as a PDF, inspect the final file for identical text and correct display before sharing.
4. After successful transfer, run action `record` with the private receipt reference, actual date in `YYYY-MM-DD` and measured educator minutes. Retain the original receipt in the centre’s controlled records. Use the logged handoff to reconcile the agreed original report charge once the billing month closes.
5. If an approved unsent copy changes, reopen the edition and obtain fresh approval. If a delivered report needs a correction, preserve the existing handoff record and create the next edition for the same learner and month. Reference the educator’s correction and repeat the exact review and handoff. The new copy names the edition it replaces and the original remains the only billable edition.
6. On withdrawal, enter the dated revocation reference against the exact guardian permission immediately and move it to Revoked. Stop pending use, close any accessible portal share in the centre’s system and follow the centre’s retention or incident procedure. When the centre has confirmed a different authorized guardian, use a fresh permission and reapprove the applicable copy. For a report already transferred before revocation, keep any incident or correction handling in the centre’s authorized records.

## Operating limits

The playbook checks one selected report per run, up to 60 timetable entries and 20 editions per learner-month. The text supports one observation and practice task, one current score and one earlier candidate score. The workflows validate entries and block changed source or routing data after educator review. They rely on the centre for the original grade evidence, the truth of the tutor’s observation, equivalence of assessment forms, the identity and authority of the educator and guardian, and final control of the approved destination. The source register and exact Markdown copies are visible to authorized workspace operators and may be retained in workflow history. Class registers, contact details and real learner data stay out of assistant examples.

Private family transfer, PDF formatting and inspection, revocation of external access, deletion and retention decisions, and issuing the invoice are centre or owner tasks. The family detail and release workflows run without a family connector. The adult enquiry workflow uses Outreach only for invited buyers.
