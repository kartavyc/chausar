# Staffing profile desk verification

The prebuilt Round B CLI passed the strict local check with **74 scenario steps passed, 0 errors, 0 warnings and 0 blocked**. The check used isolated `CHAUSAR_HOME` and `CODEX_HOME` directories, `CHAUSAR_KEY=file`, and an unset `CHAUSAR_LIVE_CODEX_HOME`. Every fixture, source line, consent response and address was invented. The connector was a sandbox stand-in. Implementation and verification took about 12 minutes.

```sh
target-parity-local/round-b/merged27c/bin/chausar playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/staffing-agency-cv-formatting-and-screening
```

| Scenario | Steps | What the check covered |
| --- | ---: | --- |
| Pilot | 28 | Scoped consent and exact-edition candidate approval. The first preview included sourced facts, job brief citations, and a missing calibration item. The test compared the entire rendered review copy and its line ledger. Three repeat handover checks created no candidate message. The agency reply left once after separate owner approval in the scenario. |
| Missing information | 16 | Missing and expired consent stopped review. An unapproved recipient change stopped before the edition. A trait-based criterion, an unknown evidence locator and an unredacted contact line each stopped assembly. |
| Duplicate | 30 | Duplicate cases stopped the workflow. The wrong approval recipient and a changed edition produced previews only. The owner could hold a valid packet. Withdrawal blocked a previously approved current edition. Scoped edition fields were erased in the test and the old source revision no longer appeared in the query. Repeated fee drafting produced one invoice draft after separate batch acceptance. |

## Sandbox correspondence

- Sent on 2026-12-16 15:40 from `con_desk` to `pilot@lantern-rail.example.invalid`.
- Prepared at step 8 by the agency inquiry workflow and released at step 9 by the scenario acting for the owner.
- Subject **CV formatting pilot for Lantern Rail Staffing**

> Hello Lantern Rail Staffing team,
>
> Thanks for asking about a profile formatting pilot. Start with one open role. Tell us the number of profiles, the submission deadline and whether you need a short evidence worksheet against the job brief.
>
> Please keep candidate details and CVs out of this email. We can review a blank layout and agree a private route with your consent custodian before any intake. Your candidates approve the exact profile and recipient, and your recruiters make the hiring decisions.
>
> Paper Kite Profile Desk
>
> If you would rather close the inquiry, reply stop.

The pilot scope, custody checklist and billing note were rendered and checked. The full candidate review copy is the [fictional profile sample](../../../../playbooks/staffing-agency-cv-formatting-and-screening/samples/profile-review.md). It matches the workflow render asserted by the pilot. The profile remained in the review workflow and the sandbox outbox contained no candidate facts.

## Operating limits

- The agency authenticates consent, confirms free text and role criteria against its originals, and verifies the exact person and approved destination. The desk cannot infer approval from candidate text or certify that the evidence is true. Recruiters make all hiring decisions.
- Markdown assembly is executable. Word/PDF styling, private candidate review, final export approval, transfer, receipt reconciliation and recipient removal are agency-controlled manual steps. A file moved outside the workspace has to be checked through the agency's route.
- The state check blocks release after a recorded withdrawal or expiry. A desk custodian still stops any off-platform transfer, handles access and reconciles originals, copies, workflow output history and backups. The test verified field removal and a scoped query, with no claim about external or historical copies.
- Economics assume five profiles, 21 minutes of review per profile, another 35 minutes for handover, a loaded cost of INR 600 per hour and INR 200 of handling cost. These are pilot estimates. Replace them with actual time, volume and costs, and confirm locally comparable quotes. The supplied report on privacy rules is secondary context. The agency needs qualified review of current obligations and its custody agreement before live intake.
