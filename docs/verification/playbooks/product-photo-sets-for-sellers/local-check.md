# Local verification of seller photo sets

The Round B built CLI returned **pass**, with zero errors, warnings or blocked steps. It ran with temporary Chausar and Codex homes and `CHAUSAR_KEY=file`, with `CHAUSAR_LIVE_CODEX_HOME` unset. The mail adapter used a stand-in mailbox. Product details, contacts, permissions, approval references and delivery receipts were fictional. Files named with a photo extension contained opaque test bytes.

| Scenario | Assertions passed | What it exercised |
| --- | ---: | --- |
| Finch | 64 | One requested welcome note, no replay, hold at desk review, exact seller approval, correction of an already approved detail shot, fresh revision and seller signoff, release preflight, handoff receipt, and one fee draft after the month closed. |
| Plover | 25 | Missing rights and category instructions, sibling image in the detail slot, forbidden main-image text, changed export bytes, and invalidated approval when old bytes were restored as a new file version. Delivery stayed blocked after rights withdrawal. |
| Dune | 14 | Case-insensitive matching stopped two active sets for the same child SKU. Review proceeded after retiring the duplicate. A repeated introduction for the existing seller created no second seller record or welcome note. |

Finch revision 1 was approved in the fixture and subsequently held for a clipped lid latch. Merely restating that issue in the next manifest did not clear the set. The repaired detail frame had a new fingerprint and file version, while the main and rear fingerprints stayed the same. The old manifest fingerprint could not authorize the corrected set. The final ledger names only revision 2 and the matching seller acceptance and receipt.

The production owner still supplies the source permissions and listing rules, checks actual image pixels and product appearance, authenticates the seller's decision, and transfers the approved files by an agreed private channel. The check covered exact workspace versions and recorded evidence, with no photography, image manipulation, external transfer, marketplace activity or invoice issuance. The billing estimate uses timed pilot assumptions and the owner enters the actual fee and tax treatment.

## Seller correspondence

The following welcome note is the only message in the stand-in outbox. Its recipient asked for one reply. The Finch intake, correction and handoff documents were rendered for private owner review. They had no simulated external send.

### One product photo set for Mica and Flax

- Prepared by the first enquiry workflow and released by the scenario's test approval.
- Stand-in mailbox `con_desk`, recipient `devika@mica-flax.example`, fixture time 2026-12-16 15:40.

> Hello Devika Iyer,
>
> Thank you for asking about product photos for Mica and Flax. We can start with one sellable variant and agree which angles, labels or included parts buyers need to see.
>
> Please tell us which SKU and marketplace category you want to start with, and whether you already have full-resolution originals or a labelled sample for a studio shoot. We will confirm the rights, shot list and quote with you before work begins. You will review the exact exported files before final handoff.
>
> Regards,
> Lantern Shelf Studio
>
> If you would rather not hear from us again, reply stop.

The other inspected seller documents appear in [rendered documents](rendered-documents.md). The version 2 [review packet](../../../../playbooks/product-photo-sets-for-sellers/samples/finch-review.md) and [handoff ledger](../../../../playbooks/product-photo-sets-for-sellers/samples/finch-handoff.md) are the full engine outputs.
