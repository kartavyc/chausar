# Food delivery listing management

Use this playbook to reconcile a delivery menu for a particular outlet and partner storefront. A restaurant that serves two brands from one kitchen, or lists one brand at two kitchens, gets a separate round for each storefront.

## Start a correction round

1. Preview and install the playbook in the desk workspace. Set the fixed round fee and billing treatment with your accountant. Connect your own mailbox if you want the permissioned inquiry queue, and enable its routine when ready. Client menu work and document rendering can be done with the routine paused.
2. Log first-contact permission in **Restaurant introductions**. The weekly queue reviews up to five invitations. Approve only the exact reply the restaurant asked for. Once the merchant accepts the scope, record the responsible editor, price approver and kitchen lead on the client and advance it to engaged.
3. Create an open **Storefront correction round** linked to that client and the organisation to bill. Record the exact platform storefront ID, physical outlet and time zone, merchant authority and eligibility references, authorized menu revision, and accepted scope and fee reference. Keep one open round per platform storefront.
4. Create a **Menu item correction** for each exact item or variant. Record its before capture, existing values and revision-specific proposed values. Keep evidence in the agreed private location and put retrieval references on the records. Price and tax questions go to the merchant's price owner and accountant. Ingredient, modifier and cross-contact questions go to the named kitchen lead. The outlet operator sets the stock decision and local effective time, and chooses the recheck date.
5. Run **Review a menu item** with the correction record ID. With no approval reference, read the private packet at the packet step. After the merchant confirms those exact values, rerun with the written approval reference and confirm the owner's question. If the row is held, resolve the named issue, move it back to draft with **Recheck**, then review it again. If it is superseded, leave its history and create a new draft.

## Capture a result

The merchant's editor checks the approval and current baseline, applies the row in their partner portal at the agreed time and captures the ticket or response. If the current listing has already changed, the editor brings it back for approval before editing. If the platform might have acted, check the existing ticket and storefront before trying again.

Run **Record the storefront result** with that exact correction ID and ticket. Use **pending** until the customer view is available, **rejected** for an explicit platform rejection, or **observed** with the capture reference, local date and observed values. Enter displayed amounts in whole paise. Use the field keys the workflow asks for when reporting tax and availability. The human reviewer checks the outlet ID, SKU, category and description against the screenshot. The workflow compares price, tax display, disclosure and availability and records whether they matched.

A storefront or item revision after approval calls for a fresh review. If a response arrives late to a superseded approval, preserve it in the merchant's evidence folder and include its reference in the handoff while opening a new correction for reconciliation. Check availability at the outlet's review date and ask for a new decision before any stock toggle.

Read the result document at the ledger step, collect it with the other rows and record the private handoff reference. The owner reconciles held and unresolved rows before closing the round. **Draft the correction invoice** prepares the one-off bill after the handoff month closes. The owner compares the fee and any tax to the accepted scope before issuing and sharing through Money.

The storefront editor, the truth of the menu and the evidence captures stay with the restaurant. The playbook checks recorded facts and keeps the approval and results ledger. It uses no delivery-platform connector. The sample and scenarios use fictional records.
