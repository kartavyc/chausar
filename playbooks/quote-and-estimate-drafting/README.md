# Quote and estimate drafting

A small trade shop forwards an enquiry with the relevant scope and price basis. The desk checks whether every line can be priced, prepares a numbered quote and tracks the exact send. The shop approves the figures and chooses whether to release each edition.

## Set up the desk

1. Preview and install with the agreed pilot fee, payment period, tax treatment and the desk's own mailbox. Use Asia/Kolkata for the workspace and review the Outreach quiet hours, approval and recipient spacing settings before enabling the weekly prospect search.
2. Create one estimating client per shop and record the approved pilot scope and named price owner. Qualify and open the pilot after the owner confirms repeat work, a dated rate card and authority to quote. Connect the shop's own mailbox and attach it to that shop record. The prospect mailbox belongs to the desk.
3. Create a quote enquiry under the shop with an unused job reference, the buyer's confirmed email, the version of the drawing or request, and the active edition number. Use letters, digits and hyphens in the reference and capitalise any letters. Check that the request concerns work specified by the shop or buyer. The reader can organise a cleared excerpt and surface questions while the owner checks the source and clears the technical scope.
4. Create a quote revision directly linked to both the enquiry and the shop. Number the first edition 1 and label it with the job reference and suffix, for example `LW-104-R1`. Enter the included work, assumptions, explicit exclusions, payment terms, rate card version, last valid date in India and the accountant's reference for the GST rate. Enter 1800 basis points for an owner-confirmed 18 percent rate, or 0 when confirmed. These inputs govern the buyer quote only.
5. Enter or paste the priced lines as JSON on the revision. Quantities use thousandths of the finished unit and rates use INR paise. For example, 3.125 m at ₹240.01 per m looks like this.

```json
[
  {
    "label": "Grey-primed wall trim",
    "unit": "m",
    "qty_milli": 3125,
    "rate_unit": "m",
    "rate_minor": 24001,
    "rate_ref": "LW-CARD-A line 20",
    "rate_through": "2027-01-30"
  }
]
```

Use the shop-approved selling rate for the exact line unit. The shop can account for labour, wastage, overhead and margin in its rate card, or price distinct agreed billable items as separate lines. The workflow rounds each extended line half up to one paise, adds those amounts, and rounds GST once on the subtotal. All quote arithmetic uses integers. A missing or zero rate, conflicting units, missing source or expiry before the buyer's validity date holds the quote. The hold names the affected line. A held edition can be corrected and rerun while it has no Outreach sequence.

## Review, revise and confirm

- Run **Review and prepare a buyer quote** with the revision record. Compare its scope with the approved enquiry and check the marked rate sources and buyer text. Approve preparation to save a text file and queue it. Open Outreach and approve the exact email and attachment separately. The target is 45 minutes after preparation review and must leave enough time before the India validity cutoff. If quiet hours, spacing or a missed slot prevents dispatch, inspect the result in Outreach.
- When the price, terms, scope or recipient changes after review, select the next edition number on the enquiry before preparing the replacement. Stop the old pending sequence in Outreach and preserve its file and history. Create a new revision with its own reason for change and run both approvals again. Use a higher number and leave prepared and sent source records and files intact. The active edition, buyer address, scope clearance and open record state are checked before sending.
- Run **Reconcile a quote dispatch** after the send slot. It records a receipt only for a confirmed, owner-approved send with the corresponding subject and attachment. If an attempt is uncertain, resolve it in Outreach and the mailbox before considering another release. If the buyer confirms receipt, verify that the reply names the edition and record its reference on that revision before marking it acknowledged. Record acceptance or loss separately on the enquiry.
- Compare the first batch against the pilot scope, link the shop’s bill-to organisation and record written handover acceptance. Run **Draft the accepted desk fee** for the completed billing month. The owner checks and issues the draft in Money and sends the issued invoice using the agreed shop channel.

## Service boundaries

The current quote format is a plain-text attachment with an identical email body. PDF conversion, drawing and rate-card transcription, material takeoffs, unit conversion, mixed-tax lines, invoice treatment, price exceptions and engineering review need the shop or its specialist. The workflow supports one INR GST rate across one to twenty lines. The owner verifies the underlying private rate source and enters the last date it applies.

Prospecting research and the scope reader can use a configured provider after activation. The local check scripts their answers. Buyer follow-ups, acknowledgment and job acceptance are owner work. The automated receipt covers connected email, so retain external delivery evidence separately if using another channel.
