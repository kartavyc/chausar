# Food delivery listing management verification

The prebuilt Chausar CLI from the local round B build returned `pass` for `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/food-delivery-listing-management`. It ran with separate temporary Chausar and Codex homes, the file key provider, and the live Codex home unset. The fixtures are fictional. Each approval and operator choice was supplied by a scenario. The one email went to an engine stand-in.

| Scenario | Passed assertions | Evidence |
| --- | ---: | --- |
| Canal Yard | 65 | The same partner SKU has distinct menu revisions, amounts, tax display and stock values at Canal Yard and Mill Court. A result submitted before approval leaves the item in draft. A ticket stays pending until the customer-view match is recorded. A capture from the other storefront does not close the row. A platform rejection is recorded separately. Replaying a verified result preserves the original evidence. Two billing runs produce one draft for the agreed fixture fee and one permissioned first reply leaves the stand-in mailbox. |
| Saffron Stair | 22 | Overlapping drafts hold the item. A withheld owner decision stays held. Price drift becomes a discrepancy and saves the observed amount. A later revision of the item or storefront invalidates the record used to capture the result. |
| Cardamom Quay | 14 | A mismatched authorized source, unresolved pricing and allergen facts, and an expired stock decision produce distinct holds. An introduction without permission sends no message. |

The strict report had zero errors, warnings and blocked checks. The approval packet, intake document, pending result, verified result, discrepancy, rejection and invoice note were also read as rendered documents. The [sample result](../../../../playbooks/food-delivery-listing-management/samples/canal-yard-result.md) is the Canal Yard match rendered from the saved observation.

## Correspondence

| Detail | Check output |
| --- | --- |
| Fictional recipient | mira@juniper-steam.example |
| Sender | con_desk |
| Scenario time | 16 December 2026 at 15:40 |
| Subject | Delivery menu review for Juniper Steam Kitchen |
| Prepared | The queue-restaurants workflow ran at step 4. |
| Released | The scenario approved the reply for this recipient at step 6. |

> Hello Mira Sen,
>
> I'm writing from Ladle Lane Listing Desk about the delivery menu review you asked us to discuss through the Canal Kitchen owners' evening.
>
> For a first look, tell us which kitchen and delivery storefront you want to check and name a dish whose online listing has been hard to keep current. If the same brand runs from more than one kitchen, tell us which one fulfils orders for that storefront.
>
> We compare the storefront with the menu your manager authorizes for that kitchen. You'll see the proposed values before approving a change, and your portal editor can check the customer view after applying it. Please keep login details and customer orders out of your reply.
>
> If you'd prefer to leave it there, reply stop.
>
> Ladle Lane Listing Desk

## Operations that use the merchant's own systems

The restaurant supplies the official menu revision and confirms outlet eligibility, tax display, ingredients, cross-contact and stock timing. The named editor uses the partner portal and supplies the before and after captures, ticket and response. The desk owner hands off the result privately and issues the bill through Money after reviewing the draft. These scenarios exercise the local approval and evidence paths with stand-ins for those decisions and records.
