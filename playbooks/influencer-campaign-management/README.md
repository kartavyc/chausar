# Influencer campaign management

Status: check passes with 0 errors and 0 warnings (7 scenarios, 339 steps), after the new check with files and the owner-issued invoice. Each protection was taken out once in a copy and a scenario failed (12 mutations). `cargo test -p chausar-market` was not run with this folder present.

What it does: a small desk agrees a brief with a brand, finds and checks creators from public pages, asks each creator once, agrees exact written terms, follows every post from draft to live link, collects figures with their source and date, prepares creator payments for the owner to make, and reports honestly at the end.

Still open
- `cargo test -p chausar-market` has not been run with this folder present.
- The bill follows the reference `monthly-billing` as of commit f6a91d3 (owner issues, PDF attached). The extension with business address, GSTIN and place of supply had not landed when this was committed; re-diff against `overdue-payment-follow-up` then.
- Posting by a by-hand list lives in `crates/social` (`docs/handover/social.md`); not used here.
- Creators post themselves. The creator sends the link, and a person confirms the post is up with the ad label in it. Nothing reads Instagram in a way its rules do not allow.
- Later: when the official publishing and per-post figures operations exist, the verify step and the two figure requests could take the platform's own numbers, labelled as the platform's. Nothing here waits for them.
- Engine gaps found: no partner audience for creators, no per-audience field visibility (only structure and word checks), no pass-through price line for creator fees, an invoice that runs once is only drafted after the month ends.
- See `business.yaml` under `check_before_relying` for what a person must confirm before relying on it.
