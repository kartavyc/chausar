# Local verification for online course packaging for experts

Version 1.0.0 passed the bundled round B CLI's strict check using isolated temporary `CHAUSAR_HOME` and `CODEX_HOME`, `CHAUSAR_KEY=file` and no `CHAUSAR_LIVE_CODEX_HOME`. The run used fictional people, records and stand-in mail and invoicing services. It recorded zero warnings, zero errors and zero blocked checks. No live account, external connection or real customer record was used.

```sh
target-parity-local/round-b/merged27c/bin/chausar playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/online-course-packaging-for-experts
```

| Scenario | Passed checks | Evidence |
| --- | ---: | --- |
| `ruler` | 53 | One consented enquiry reply and stable repeated package runs across two days. Two included sources, one excluded source, two lessons and two scored outcomes. The workflow rejects different fingerprints and records exact written acceptance after owner confirmation. Money waits for the acceptance month to close, drafts one synthetic invoice for ₹8,500, issues it as `INV/2026-27/0001` due 15 January 2027, and returns it on rerun. A later correction resets acceptance and leaves the issued invoice count at one. |
| `holds` | 18 | Missing and expired permissions, an uncovered source, an assessment using an unknown source and a clip missing complete accessibility evidence all block preparation. A recorded withdrawal blocks billing and no package files are created. |
| `revisions` | 19 | Duplicate intake creates no new prospect or reply. Duplicate pilot records block preparation. Changed learner bytes prevent acceptance. A correction opens revision 2 while retaining the historical bytes, and the workflow refuses a second discretionary correction. The quoted price template renders the configured GST in this scenario. |

The learner guide, instructor pack and handoff sample were compared byte for byte with the synthetic workflow output. The proposal and intake were inspected as rendered documents. The workflow only renders the course handoff locally. The stand-in mailed one invited reply, reproduced below.

## Stand-in correspondence

- When: 2026-12-16 15:40
- To: `mina@fern-workshop.example`
- From: `con_course_desk`
- Subject: A pilot for Ruler Skills
- Prepared by: step 2: the workflow review-course-enquiries ran
- Released by: step 13: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Mina Fern,
>
> I’m writing to the address you approved for a reply about Ruler Skills.
>
> We help experts turn an existing class into a small self-paced module. A pilot starts with one skill you already teach. We prepare a learner guide with practice, an instructor answer and scoring guide, and a private handoff for you to check. You confirm the teaching and permission to use the source material.
>
> Would you tell me which class already teaches the skill, what a learner should be able to do after the module, and where you would like to test it? A short description is enough for now. Please keep recordings, participant details and account access out of your reply.
>
> Thanks,
>
> Loomleaf Learning Desk
>
> If you’d rather end this conversation, reply “stop”.

## Limits and owner work

- The scope is one English pilot with one to three lessons. Generated deliverables are editable Markdown. The referenced synthetic clip and caption filenames exercise the manifest path. The check neither makes nor plays those files.
- The expert verifies source licences and locators, factual accuracy, quality of the scored tasks, caption accuracy, complete text alternatives and private learner access. The desk and expert handle transfers, platform uploads, rights withdrawals and removals through the agreed private route.
- The engine checks through closed calendar months even for a one-time invoice. The owner reviews the signed amount, tax and current acceptance before issuing from Money. The sandbox PDF proves a non-draft document reference; the test printer does not verify live PDF layout.
- Labour, revision time and tooling economics are estimates. Replace them with the desk's measured time and booked costs from the first five pilots. Confirm current vendor requirements, licence scope and accountant-approved settings for live work.

## Exact files

Under `playbooks/online-course-packaging-for-experts/`

```text
README.md
billing.yaml
business.yaml
connectors.yaml
delivery.yaml
fixtures/holds.yaml
fixtures/revisions.yaml
fixtures/ruler.yaml
instructions/evidence-reader.md
instructions/learning-editor.md
measure.yaml
messages/first-reply.md
messages/handoff.md
messages/intake.md
messages/invoice-review.md
messages/proposal.md
objects.yaml
playbook.yaml
routines.yaml
sales.yaml
samples/instructor-pack.md
samples/learner-guide.md
samples/ruler-handoff.md
skills/course-evidence/SKILL.md
team.yaml
tests/holds.yaml
tests/revisions.yaml
tests/ruler.yaml
workflows/package-course.json
workflows/review-course-enquiries.json
```

Under `docs/verification/playbooks/online-course-packaging-for-experts/`

- `local-check.md`
