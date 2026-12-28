# Tutor progress reports verification

The supplied Round B CLI ran `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/tutor-progress-reports` in the public checkout with temporary Chausar and Codex homes, `CHAUSAR_KEY=file` and `CHAUSAR_LIVE_CODEX_HOME` unset. The check uses invented centre, learner and recipient records. Educator and owner choices and the private handoff receipts are scenario fixtures.

| Scenario | Passed steps | Evidence |
| --- | ---: | --- |
| Guardian pilot | 42 | One invited adult reply in the stand-in mailbox. Repeated runs on the same and next day produced the same family preview. The test pins the exact Markdown in the preview, approval snapshot and release result. The edition lists four timetable rows, one dated observation and a change of two points between equivalent tests. The receipt produces one ₹350 draft invoice after the billing month closes, even when billing is run twice. |
| Evidence and permissions | 34 | A missing register, observation on a missed lesson, impossible score, learner address, sibling route and expired permission were rejected. The held cases distinguish a missed assessment from a month with no scheduled assessment. Changed evidence and guardian codes invalidate approval. Entering the revocation reference blocks release immediately, and moving the permission to Revoked continues to block release. |
| Duplicate and correction | 17 | A duplicate original and a skipped edition were rejected. The replacement names the original and requires its own educator approval. Different support conditions suppress the comparison and retain the current verified score. The replacement is ineligible for billing. |

**Result:** Pass. Zero errors, warnings or blocked steps across 93 successful assertions and actions. The [family report sample](../../../../playbooks/tutor-progress-reports/samples/november-fractions.md) is the exact rendered Markdown from the normal scenario. The generated family copy excludes the guardian route and source references, which appear only in the private review and records.

## Adult buyer correspondence

The check prepared this single adult prospect reply at step 7 and approved it at step 8. Its destination was the fixture address `coordinator@willow-tuition.example`, using the stand-in `con_tpr_desk`. Guardian delivery and receipts were simulated through the workflow, with no family correspondence, network activity or issued invoice.

**Progress reports for Willow Tuition**

> Hello Lita Bell,
>
> Thank you for inviting us to discuss progress reports for Willow Tuition. We can start with one subject and a single reporting month. Your educator checks the lessons, observations and any marks before approving each report. Your centre then shares it privately with the guardian you verified.
>
> Could you tell us approximately how many reports you usually write, who could review them, and whether your tutors already keep dated notes? Please leave names, marks and guardian contact details out of this reply. We can show you an example with invented data.
>
> Linden Tutor Report Desk
>
> If you would prefer us to close the enquiry, reply “stop”.

The normal scenario also checks the rendered pilot offer, evidence intake and internal invoice review copy.

## Limits while using the playbook

Educator identity, evidence truth, equivalence of assessment forms, guardian authority and the live destination are verified by the centre. The external transfer and final recipient check happen in the centre’s own private channel. The centre is responsible for restricting previously shared access and for its retention and incident procedures. PDF formatting and inspection and invoice issue remain manual. The supplied privacy research is secondary commentary. Verify current duties and retention requirements before using live learner information.

The preparation, review and rework time assumptions, loaded labour cost and allocated tool cost are pilot estimates. Replace them with timed first-batch records and actual operating costs. The price in the fixture is an example of the owner’s input. The workspace check covers the playbook data and workflows using the supplied binary. The parent task owns Cargo and engine testing.
