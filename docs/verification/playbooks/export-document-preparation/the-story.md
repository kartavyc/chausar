# Export paperwork desk verification

All parties, references and source data below are fictional. The strict check used isolated temporary homes and the sandbox mailbox. All seven scenarios passed, with 111 assertions and zero errors, warnings or blocked checks.

## Shipment and failure cases

| Scenario | Assertions passed | Evidence |
| --- | ---: | --- |
| `one-checked-shipment` | 42 | An opted-in referral receives one sandbox reply. The owner holds and then signs an exact draft. Two reruns verify the existing file. The original and linked correction each record a handoff. December billing makes one service-fee draft, including when rerun. |
| `asked-to-change-value` | 10 | The owner's declined scope stops preparation. Closing the record keeps it out of later runs. |
| `bank-reviewed-credit` | 8 | The bank-reviewed credit document agrees with the shipment documents. JPY and KWD totals stay in their own minor units. |
| `changed-after-signoff` | 22 | The first signoff advances the shipment version and rejects an edit using the previous version. A changed engagement, a different billing customer and a changed source each hold handoff. A fresh signoff clears the earlier receipt. The owner confirms a new receipt and the workflow rechecks the file and engagement before recording handoff. |
| `conflicting-sources` | 9 | Invoice quantity and extension, declared totals, consignee, warehouse counts, forwarder weight and letter-of-credit terms disagree. The report identifies the conflicting sources and the missing bank review. |
| `missing-sources` | 10 | Missing source snapshot produces a blocking finding and no draft. |
| `repeated-rows` | 10 | Duplicate order row and carton each produce a finding and stay blocked on repeat. |

The totals were recalculated independently from the source bundle using decimal amounts. The resulting pack shows USD 501.85 and EUR 67.50, 63 pieces in four cartons, 23,600 g net and 26,300 g gross. Each carton and invoice line in the sample names its original row.

The filing reference in the story is an owner-entered acknowledgement. The pack is a local editable draft, with no customs filing, official certificate or transmission of shipment files in the check.

The signed snapshot records the billing customer ID and engagement version reviewed by the owner. The current billing relation must match that ID for handoff and billing. Earlier snapshots can still use the customer relation recorded at signoff.

Receipt recording checks the shipment version with `objects.update`. `playbooks.move` reads the guard and then calls `objects.move`, which has no expected-version argument. The final transition and the receipt write run as separate operations. The scenarios verify the checks at each step and do not simulate an edit between those operations.

## Sandbox correspondence

- Subject: A paperwork check for your next shipment
- Story time: 2026-12-16 15:40
- To: tara@larkspur.example
- From: con_export (desk sandbox mailbox)
- About: ep_referral Larkspur Paper Goods
- Prepared by step 1: the workflow review-introductions ran.
- Released by step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's).

> Hello Tara Vale,
>
> You asked about export paperwork through the Paper Makers Export Clinic. If there is a shipment in view, please tell me which purchase order it is, the destination and who will review the papers at your forwarder. Please leave attachments and bank details out of this first reply.
>
> I can explain how we compare your order, invoice draft and carton tally before your forwarder reviews the pack.
>
> If the shipment has already moved or you'd prefer no further email, reply stop.
>
> Firline Export Desk

## Pilot measurements and remaining manual work

Review minutes, the owner's hourly cost, preparation costs and the rework allowance are estimates. Time the first five cases, use the owner's normal hourly rate and record amendments through the first ten handoffs before replacing those assumptions.

The owner transcribes the private originals into the snapshot and verifies the review references. The exporter and its specialists confirm the route documents, classification, origin, tax, certificates and realisation obligations. The forwarder handles submission and gives the owner its acknowledgement. Billing can draft the one-time fee after the handoff month has closed. The owner issues and supplies the bill in Money.
