# B2B lead list research

Status: check passes with 0 errors and 0 warnings (5 scenarios, 119 steps). Each protection was taken out once in a copy and a scenario failed, for 20 of 21 mutations; the exception is that billing only orders whose state is delivered: with no delivered rows nothing is drafted whatever the filter says, so no scenario can tell it apart. `cargo test` was not run. A reply-triggered step in a scenario sometimes misses its window when the Mac is under heavy load, so a run can fail on one step and pass on the next.

What it does: a small desk that sells researched company lists to small sellers agrees a brief with the client, finds companies and the contact point each publishes on its own pages, checks every row (source page and date, the site's rules for readers, how fresh it is, business and not personal mailbox, a reason for any named person, a verifier's report for any guessed address, the suppression list), shows a person a sample, delivers the list as a spreadsheet with a covering letter that names the companies in it, the ones with no published contact point and the ones left out with the reason, replaces rows that bounce, takes people who ask to be left alone onto a suppression list, and bills a setup fee plus a price for each delivered row that has a contact point.

Still open
- No email verifier is connected. A person runs one outside and enters its answer on the row; a guessed address is delivered only with a valid answer. A connector would remove that step.
- A site's rules for readers are looked at and recorded by a person (`site_allows`, `terms_checked_on`); there is no tool that reads them.
- The check program used to test this folder did not know `service_code` or `reverse_charge` in `billing.yaml`, so neither is set. Add them when the program that ships has them.
- `cargo test` was not run with this folder present.
- The client sends to the list; this desk writes only to the client. The client is told in the brief, in words, that it answers for what it sends.
- See `business.yaml` under `check_before_relying` for what a person must confirm before relying on it.
