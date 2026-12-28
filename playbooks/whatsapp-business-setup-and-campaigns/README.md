# WhatsApp Business storefront and first campaign

For a local shop that wants a usable WhatsApp Business storefront and one small promotion for customers who chose to receive offers. The shop keeps control of the device, account, contact mapping and final release. Chausar prepares the setup pack, checks the proposed batch, records the owner's decisions and reconciles the observation.

## Run the playbook

1. Preview and install the playbook. Set the fixed setup fee and invoice terms. Activate the workflows from the installation. Connect a desk mailbox only if you want owner-approved email replies to inbound enquiries or introductions.
2. Record the enquiry, including the request to be contacted, under **WhatsApp setup enquiries**. Run **Review new WhatsApp setup enquiries** to prepare the first response. Fill the **WhatsApp shop setup** record and complete the qualification review. Use the Business app route only. Keep account credentials, recovery material, contact details and unredacted evidence in the shop's systems.
3. Move the shop through **Agreed** and **Configuring** after agreement. Run **Prepare the storefront and signup pack**. The owner enters the settings, tests the replies and opt-out handling, and records redacted proof. Run **Confirm owner-operated setup**. With the billed organisation recorded, **Prepare the verified setup invoice** creates one draft, asks for the owner's decision on issuing, and returns the finished PDF and cover note for manual sharing.
4. Add a **WhatsApp pilot batch** to the verified shop and run **Approve the exact WhatsApp pilot copy**. Compare the offer to the shop's facts. Use the exact rendered copy for the app preview. Move the batch back to Draft and review again if the offer, account, language or wording changes.
5. Enter the live preview and the current account-wide suppression snapshot. Run **Review a one-time manual pilot handoff**. Remove any excluded key on the shop device and enter a new preview and suppression snapshot before repeating the check. The owner rechecks the live inbox and selection immediately before release. A new stop, a changed preview or an expired window means abandon that handoff. The window lasts at most 15 minutes from the earlier of the preview and suppression check.
6. Record one observation for each handed-off key from the owner's private evidence. Apply stops on the device and in the shop record before reporting. Run **Reconcile the pilot observation**. A missed window can be reconciled as unattempted. For interrupted recording, inconsistent app evidence or an uncertain attempt, leave the reservation in place, settle what happened using the original app activity and do not reuse the batch.

## Data entry

Dates with times need an ISO 8601 offset. For campaign candidates and results, use stable keys such as `wa-amber`. Keep the key-to-number mapping on the owner's side. Use private opaque references such as `stops/review-a`. Workflow history shows the audited data and owner decisions, so keep raw messages, contact numbers and receipts out of these fields. These examples describe the JSON fields on the record forms.

| Record and field | What to enter |
|---|---|
| Shop `catalogue` | One to 25 objects with `name`, `description`, `display_price` and `photo_ref`. Use the owner's agreed price display and permissions-cleared image reference. |
| Shop `setup_proof` | `account`, `profile`, `catalogue`, `catalogue_items`, `quick_replies`, `quick_reply_count`, `greeting`, `away`, `labels` and `stop_test`. The evidence entries identify the redacted screenshots or owner test notes. The two counts are integers. |
| Shop `register` | `account`, `evidence` and `rows`. Each row has `key`, `affirmative` (a boolean), `scope` (`whatsapp_offers`), `wording` (the exact signup text from the pack), `language` (`en` or `hi`), `source` (`counter_form`, `shop_form` or `inbound_signup`), `at` and `ref`. Enter one row per key. Retain the shop's underlying proof and historical changes privately. |
| Shop `suppression` | `account`, `as_of`, `evidence`, `complete` (true after a full check) and `rows` of `key`, `at` and `ref`. Log a stop in any wording or channel, keep existing stops, and update the live app list. Capture the snapshot after checking the preview. |
| Batch `preflight` | `account`, `batch`, exact rendered `body`, `language`, `checked_at`, `evidence`, `available` (true after checking the feature on the device), `capacity` (the number the operator confirmed can be handled), and `keys` (one to 100 distinct candidate keys). |
| Batch `observation` | `account`, `batch`, exact `body`, observation `as_of`, `evidence`, and `attempted_at` if attempted. Each entry in `rows` includes `key`, `status` (`delivered`, `failed`, `unresolved` or `unattempted`) and boolean `replied`, `opt_out` and `complaint`. Mark any uncertain delivery `unresolved`. |

The workflow writes the copy approval, shop reservation, handoff and final result fields. Keep those records intact. The shop reservation is single-use. For a later campaign, scope a new engagement before making a new batch. The checker reads up to 1,000 rows each in the permission register and suppression snapshot and holds the pilot if either exceeds that boundary. These are service limits.

## Manual boundaries

The owner confirms the current Business app feature and any charges, makes all account changes, maintains source evidence, applies live stops, presses send and interprets delivery indicators. This package includes a route referral for number migration or a multi-agent Business Platform operation. A separate provider assessment is needed for those cases. The workflow checks owner-entered records against one another. It cannot see app state, authenticate evidence, or make the database check and manual send one operation.
