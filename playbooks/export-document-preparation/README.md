# Export paperwork desk

Use this playbook when an Indian exporter has a confirmed order, a small shipment, and a forwarder or broker who will review and file the papers. The workspace produces an editable Markdown pack with commercial invoice drafts by currency, a packing list, forwarding notes and evidence. The exporter and forwarder check their official forms, sign and file through their own processes.

## Set up and take an order

1. Preview the playbook, set your service fee and accountant-confirmed tax answers, then install. The introduction routine is optional. If you enable it, choose your own connected mailbox, keep the queue private and approve each requested reply in Outreach. An introduction needs the location and reference of the exporter's permission.
2. Open an **Export desk client** enquiry. Set up the ordinary Money **Customer** for your service invoice, link it to the enquiry, and record the confirmed order, named exporter contact and forwarder. Move the enquiry through Offer and Engage after agreeing the scope in writing. Use `playbooks.move` for guarded moves if operating the records through the CLI.
3. Create an **Export shipment**, link the engagement and the same billing customer, and record the scope decision. Use Standard only after the exporter and broker confirm the shipment is suitable for ordinary preparation. Refer specialist cases. Decline any request to misstate value, goods or origin.
4. Keep the original documents and their amendments in the private workspace. Transcribe the values from the current editions into the shipment's **Source snapshot JSON**. Start with the [fictional source bundle](../../docs/verification/playbooks/export-document-preparation/source-bundle.json) as a schema example. Replace the example values with your own issuer data before running the workflow.

## Source snapshot fields

| Section | What to record |
| --- | --- |
| `exporter` | Legal `name` and `address`, recorded `iec`, and references `gst_registration_ref`, `bank_ad_ref`, `tax_route_ref`. Enter the references from your advisers. Keep account credentials and account numbers out of the snapshot. |
| `reviews` | Write `exporter` and `forwarder` as named reviewers and their dated review references. Provide `classification_origin_ref` and `certificates_ref` for the classification, origin and certificate decisions they checked. For an LC, add the named bank reviewer and their reference in `bank`. |
| `documents` | Enter `order`, `invoice`, `packing` and `forwarder`. Include `credit` for a letter of credit. Each document needs `ref`, `revision`, `date` (YYYY-MM-DD), `evidence` (a private file locator), `header` and `rows`. |

Use the same order `line` identifier to connect rows across documents and a `row` marker that someone can find in the original. The order, invoice and credit documents each carry their own declared `totals` in integer minor units by currency. Their line rows carry `group`, `currency`, `unit_minor` and `line_minor`. Use the exporter-confirmed invoice group reference for each line. Keep different currencies in separate groups. A group is one invoice draft in the pack, even when another invoice group uses the same currency. Add your freight or insurance to a separately reviewed official form if applicable.

Order, invoice, forwarder and credit line rows share `description`, eight-digit HS text, two-letter `origin`, `qty`, and `unit` set to `pcs`. Keep buyer, consignee, addresses, destination, Incoterm and named place in their headers. For the commercial documents add `payment_mode` (`direct` or `LC`) and the source's own `payment_terms`. For packing, supply the consignee, address and destination. Packing and forwarder headers also record their own `packages`, `net_g` and `gross_g`.

For each homogeneous physical carton, add one packing row with its unique `package`, order `line`, piece count and `pcs` unit, whole-gram `net_g` and `gross_g`, and `length_cm`, `width_cm`, `height_cm` in whole centimetres. Several cartons may reference one order line. Confirm any conversion and preserve the original units before entering the issuer-approved values. Leave mixed cartons, non-piece orders, mixed-currency invoice groups and orders with freight, tax, discounts or credits baked into the merchandise totals for separate review.

Limits are 80 rows per document, 64,000 snapshot characters, up to 100,000 pieces per row and up to 1,000,000 minor units per item. Currencies are AED, EUR, GBP, INR, JPY, KWD and USD. Enter JPY in whole yen and KWD in thousandths. Report other currencies or layouts to the owner for separate handling. The differences list shows up to 500 findings at a time. Correct the sources and run again to uncover any beyond that limit.

## Review and hand off

- Run **Prepare an export paperwork revision** with the shipment record ID. If there are differences, find each row in its cited source, request corrections from the issuer and update the snapshot from the corrected edition. The workflow does not change any source value.
- Verify the originals, specialist decisions and supporting written reviews. Read the exact draft in the human question and choose Sign or Hold. After a signoff, Files keeps an editable Markdown copy with the shipment ID and source version in the filename. Treat edits to the document as a new revision requiring review. Running the same revision again verifies the existing file and never replaces different bytes.
- After sharing the approved revision privately, run **Record the checked handoff** with the authorised recipient's dated receipt for that file. This workflow uses the playbook's guarded transition. When the forwarder provides an acknowledgement, enter its reference and use the guarded Filing event. If an original already handed over needs a revision, open a separate shipment with **Superseded shipment record** linked to it. Tell the recipient which version it replaces.
- Run the installation's billing routine to draft the once-only fixed fee after the handoff month closes. The owner issues it in Money and supplies the issued invoice directly. The commercial amounts in the export pack are kept separate from this bill. Linked corrections do not create another fee.

The desk does not verify live regulatory rules, read source PDFs automatically, classify goods, determine restricted status, produce official forms, certify origin, sign, file or calculate regulatory days. Physical counts, conversions, official forms, authorised transmission, filing acknowledgements and realisation follow-up stay with the owner and the relevant specialist.
