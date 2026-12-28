# Property listing media and copy pack

For an authorised broker preparing an English residential resale or rental. The playbook checks a numbered source packet, prepares reusable portal and share-card copy, and gives the broker's designer a photo order, captions, brochure briefs, and an optional illustrated-plan brief. The same private handoff has a fact and rights index.

## Set up the desk

1. Preview the installation. Set the desk identity, private mailbox, service fee and accountant-approved invoice settings. Keep routines paused while rehearsing the process from the fictional fixtures.
2. Create an invited introduction card only when the broker expects a note. **Find invited property brokers** reviews up to twelve queued cards and stages one introduction for an eligible new brokerage. Review it in Outreach before approving.
3. When the broker asks for a quote, move the account to Quoted and record their email consent for purpose `quote` from the actual request. Run **Send listing pack offer**. Once scope, fee and approver are agreed, activate the brokerage. Record consent for purpose `onboarding` before running **Request listing evidence**. Each note needs its own Outreach approval.
4. Create the Money billing organisation. Open one listing job for the brokerage and link the organisation. Use a stable short code without an address or tenant identifier. Set its current edition to 1. Create a linked edition in Intake and record the snapshot alias, source clearance and scope decision before entering the facts.

Use references to source material in the client's approved private storage. Keep original documents, private addresses, identity details, signatures, tenant names, private contacts and access information outside the packet. Verify the exact clean photo derivatives, including picture content, metadata and rights on the proposed channels. Keep the broker's own private contact on the brokerage record.

## Prepare the evidence packet

A listing edition holds the INR asking amount as Money and a normalised JSON packet. The source excerpts can stay in the formats the broker uses. The desk owner extracts the relevant fields and includes precise locators. [The Larkfield fixture](fixtures/larkfield.yaml) is a complete worked example.

| In the edition | Input |
| --- | --- |
| Edition controls | Use `edition_no: 1` and `change_kinds: [initial]` for the first issue. For edition 2, carry over the listing's `revision_ref` as `change_ref` and tag each affected part from `terms`, `facts`, `rights` and `layout`. Use a fresh `packet_ref` for the replacement. |
| Authority and advertising | `authority: cleared` needs a written marketing authority reference. `scope: standard` needs a reference to a human review of the specific jurisdiction and channels. Use `unresolved` or `specialist` when project disclosures or advertising requirements need review. |
| Property | Set `transaction` to `sale` or `rent`, with `transaction_ref`. Use `fact_status: reconciled` only after material conflicts are resolved. In `property`, add kind (`apartment` or `house`), public locality, bedroom count, and their individual locators. `property.area` takes the documented number as a string, `carpet` or `built_up`, `sq_ft` or `sq_m`, and a locator. Keep the original basis and unit. |
| Features | Use a list of up to five distinct entries, each with `id` and `ref`. Supported IDs are `balcony`, `lift`, `parking_space`, `separate_kitchen`, `utility_room` and `ground_floor_entry`. Use an empty list when no feature is documented. |
| Asking terms | `market.price.status` is `confirmed`, `unconfirmed` or `withheld`. A confirmed amount needs the edition's `asking_price` and the packet's confirmation date `on` and written locator `ref`. Include only total sale asking price or monthly asking rent in this field. |
| Availability | `market.availability.status` is `available`, `unconfirmed`, `under_offer` or `withdrawn`. Available needs a date and evidence independent of the price. An under-offer or withdrawn status blocks handoff. A confirmation older than seven days is omitted from buyer copy and described as awaiting confirmation. |
| Selected photos | Use one to twelve unique JPG or PNG filenames with version aliases, written grants for portal, brochure and share card, a recognised room role and human privacy review. Put a living-room or exterior photo first. Use an approved export name that reveals only the area shown. |
| Plan | Use `mode: illustrate` only with the exact redacted drawing reference and version, cleared brochure rights, reviewed privacy, one unit and a unique source room marker and locator for every listed dimension pair. A plan agreed out of scope uses `mode: omit` and `reason: agreed`. Keep original units and dimensions. The brief requires the designer to label it as an illustration. |

Use ISO dates such as `2026-12-16`. Use short evidence aliases with a page, row or drawing marker. Check that all labels and aliases can safely appear in private broker correspondence. Buyer copy carries the approved locality and public facts. The private source index is for the broker and their reviewers.

## Review and release

1. Run **Prepare a property listing pack** with the edition record ID. Resolve any hold against the redacted documents or permissions. The editorial agent receives a subset of the proposed buyer copy, and the owner sees the full rendered subject and body.
2. Compare the exact preview to the source documents, contact and each selected derivative. The **Prepare this exact handoff** choice stages an Outreach draft. Review the recipient and complete message in Outreach and approve that separately before it can leave. The draft is conditioned on the current edition, open job, edition state, marketing authority and recipient address.
3. Let the broker or their designer finish the brochure and share-card exports and any plan illustration. They check final dimensions, crops, image resolution, file size, channel requirements and current terms before publication. Use the agreed private route to exchange approved binary files.
4. Match the broker's written decision to the exact sent subject and receipt. Run **Record the broker's listing decision** with the current edition ID and a short reference to the written reply. A correction advances the open job to edition 2. Create that snapshot with the same correction reference and run preparation again. A confirmed acceptance marks the job billable. An older edition, an unsent receipt or a further scope change requires owner review.
5. **Draft accepted listing invoices** drafts the service fee once for each eligible job in the closed period. Check the job, exact accepted edition and billing organisation in Money. Issue the invoice there and deliver the issued PDF privately.

Once an edition enters Outreach, treat its source packet and edition number as fixed. If authority, scope, media or facts change, withdraw that edition before editing or replacing it, stop pending outreach and tell the broker which edition to quarantine if it already left. Cancel open jobs and clear their pending handoffs before closing a brokerage. On a stopped or uncertain receipt, inspect Outreach before deciding how to recover. Scope the next paid job explicitly when replacement falls outside the included round.

The engine validates the recorded attestations, dates, structured evidence and exact message. It cannot inspect the underlying title, grants, files or final artwork. The owner resolves scope and intermediary access, compares the actual files, and verifies that dates and permissions are still current at release. The pack accepts one English marketing edition per snapshot. Other languages, project disclosure review, plan drawing, final art, portal publication and manual takedowns go through the broker and their reviewers. Editing source fields in place after preparation is outside the edition workflow. The Outreach guards check the named fields and the exact approved message, while the full record versions are checked after the owner preview and before draft creation.
