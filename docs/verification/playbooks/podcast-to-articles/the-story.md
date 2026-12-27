# Podcast articles and show notes verification

The strict playbook check passed against the supplied merged27c Chausar binary with isolated homes and a local file key. The scenarios used fictional records, scripted agent answers and stand-in approval gates and mailboxes. No external account, model or connector was used.

| Scenario | Passed | Failed | Messages delivered in the sandbox |
| --- | ---: | ---: | ---: |
| `benchroom` | 49 | 0 | 5 |
| `duplicate-and-withdrawal` | 16 | 0 | 0 |
| `editorial-holds` | 20 | 0 | 0 |

The check reported zero errors, warnings and blocked checks.

## Producer journey

- **Written copy for Flint Shelf Audio** went to `kia@flintshelf.example`. Prepared at step 3 and released at step 4 by a scripted owner approval.
- **One-episode editorial pilot for Benchroom Voices** went to `dev@benchroom.example`. Prepared at step 9 and released at step 10 by a scripted owner approval.
- **Repair notes the next volunteer can use | Editorial package 1** went to `dev@benchroom.example`. Prepared at step 16 and released at step 20 by a scripted owner approval.
- **Repair notes the next volunteer can use | Editorial package 2** went to `dev@benchroom.example`. Prepared at step 28 and released at step 29 by a scripted owner approval.
- **Wickline Editorial invoice INV/2026-27/0001 for Repair notes the next volunteer can use** went to `dev@benchroom.example`. Prepared at step 42 and released at step 43 by a scripted owner approval.

The workflow prevented acceptance while the first edition was still waiting for its own sending approval. The producer requested one change to the show note about the two parts of the bench card. The second edition replaced “Use two spaces on a bench card” with “Separate the visitor’s account from the bench observation.” Both editions went through the same checks and approvals. The replay after acceptance, followed by another run the next day, prepared no extra handoffs.

The producer’s written acceptance of edition 2 made one invoice eligible. The sandbox checked the issued invoice `INV/2026-27/0001` at INR 4,500 and sent one cover note with its PDF. Running billing again produced no additional invoice email.

## Evidence review

Both delivered articles contained 825 words. The independent check read the fictional transcript fixture, located each literal excerpt in its single source row and checked the speaker, enclosed range and private evidence reference in both handoffs. It also checked all five show-note anchors and the cited ranges for each of the eight article paragraphs.

| Quote | Source segment | Speaker | Range |
| --- | --- | --- | --- |
| Let them finish the story before you reach for a tool. | `arrival` | Lina Voss | 01:23–02:51 |
| We write down the customer's words first. | `labels` | Lina Voss | 02:51–04:41 |
| A good handover saves a second interview. | `handover` | Lina Voss | 07:02–08:50 |
| You describe the condition you saw and how often. | `under-test` | Dev Rowan | 04:41–06:33 |
| Write enough to help the next person. | `privacy` | Lina Voss | 10:20–12:05 |

The ad at 06:33–07:02 and unclear speech at 12:05–12:22 appear only as withheld ranges in the private index. The producer’s approved disclosure appears alongside the article, show notes and newsletter blurb.

The exception scenarios held duplicate episode keys, missing reuse permission, a specialist claim, missing sponsor wording, overlapping timestamps, altered quote text, incorrect speaker credit, an ad-based citation and an editor’s concern about attribution. Withdrawing clearance made a pending handoff fail its approval checks. The withdrawal workflow then stopped that sequence with zero deliveries.

[Original transcript fixture](../../../../playbooks/podcast-to-articles/fixtures/benchroom.yaml) · [Complete second-edition handoff](../../../../playbooks/podcast-to-articles/samples/benchroom-package.md)

## Other correspondence

### Written copy for Flint Shelf Audio

Hello Kia Reed,

I’m writing after your introduction through Rivet Studio. You mentioned the short description for your episode on storage labels.

I turn a cleared episode transcript into an article and show notes. Each pull quote comes with its speaker and a time range, so your editor can hear it in context before using it.

If a paid pilot for one English episode would help, reply with the episode you have in mind and who reviews the copy. I’ll follow your lead on whether to continue.

Asha Vale
Wickline Editorial

If you would prefer no further contact, reply “stop”.

### One-episode editorial pilot for Benchroom Voices

Hello Dev Rowan,

For one episode we’ll prepare an English article of 800 to 1,500 words, show notes with timestamps, five pull quotes, a title and description, and a short newsletter blurb. A private source index lets your reviewer find the supporting statements and quotes. The price is ₹4,500 for the accepted package, with one consolidated correction included.

Please reply with the episode identifier, runtime and a private copy of the English transcript with segment times and speaker names. We also need the documented reuse permission for the host and guests, the name of your editorial approver, the intended reader, and an example of your house style. Flag any ads, off-record remarks, uncertain speech or claims that need specialist review. If the episode is sponsored, include the agreed disclosure for this package.

We’ll confirm a review date when the materials are complete. Your team will decide whether and where to publish. If the pilot works for you, confirm the scope and price in your reply.

Asha Vale
Wickline Editorial

### Wickline Editorial invoice INV/2026-27/0001 for Repair notes the next volunteer can use

Hello Dev Rowan,

Invoice INV/2026-27/0001 for the accepted editorial package for Repair notes the next volunteer can use is attached as a PDF. It was issued on 4 January 2027 and is due on 18 January 2027.

Your episode charge
Accepted podcast editorial package · ₹4,500

No GST was added.
Total due: ₹4,500.

Please include the invoice number when paying by the method agreed with us. If you need us to check any detail, reply with the invoice number and the episode identifier.

Asha Vale
Wickline Editorial
