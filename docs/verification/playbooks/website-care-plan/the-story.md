# Synthetic client correspondence

Both messages went through the local stand-in mailbox during the Alder scenario. Every choice and approval came from the scenario.

## Messages recorded by Outreach

### Website care for Birch Frame Repair

- Recorded 2026-12-16 15:40 in the workspace's story clock
- Recipient `owner@birch-frame.example`
- Stand-in mailbox `con_care_desk`
- About wcp_intro Birch Frame Repair
- Prepared by step 2: the workflow find-care-inquiries ran
- Released by step 3: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello,
>
> You agreed that your web partner could introduce us about upkeep for birch-frame.example. I can help you work out whether routine care fits the site.
>
> Could you tell me who controls WordPress and hosting, whether you have a staging copy, and when someone last tested a restore? A short note is enough. Please keep passwords, recovery codes and customer form submissions out of the reply.
>
> If you want to stop hearing from us, reply stop.
>
> Alder Website Care

### 2026-12 website care for alder-dental.example

- Recorded 2027-01-05 10:10 in the workspace's story clock
- Recipient `owner@alder-dental.example`
- Stand-in mailbox `con_care_desk`
- About wcp_month Alder Dental Studio, December
- Prepared by step 32: the workflow review-care-month ran
- Released by step 33: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello,
>
> Here is the care report for **alder-dental.example**, covering 2026-12-01 through 2026-12-31 inclusive.
>
> **Availability and coverage**
>
> 708 successful of 710 observed checks. 744 expected and 34 unobserved. 99.72% successful among observed probes. Source ALD-DEC-MONITOR. This is a sample of scheduled checks, so gaps leave site availability unknown for those times.
>
> **Health checks**
>
> - Backup captured (2026-12-16, observed, ALD-BACK-27): A dated files and database snapshot is in the owner-controlled backup store.
> - Restore rehearsal (2026-12-16, observed, ALD-RESTORE-27): The snapshot opened on staging and the home and contact routes passed.
> - Critical routes (2026-12-16, observed, ALD-PAGES-27): Home and contact returned HTTP 200 before and after the window.
> - Synthetic enquiry form (2026-12-16, issue, ALD-FORM-27): The updated form failed the synthetic test. The previous version delivered the test message after rollback.
> - Certificate and domain dates (2026-12-16, observed, ALD-EXPIRY-25): Certificate expires 2027-02-18 and the domain registration expires 2027-06-10.
> - Page performance (2026-12-16, observed, ALD-SPEED-27): The mobile home-page score was 72 at baseline and 75 on the same test setup.
> - Broken links (2026-12-16, observed, ALD-LINKS-27): Zero broken links in the six agreed public pages.
> - Defensive health check (2026-12-16, unavailable, ALD-SCAN-GAP): The host health summary was unavailable for this export. Ask the account holder for a dated copy.
>
> **Changes**
>
> - ALD-11 (Opening hours on contact page): Friday 09:00 to 16:00 → Friday 09:00 to 17:00. Verified as Friday 09:00 to 17:00 on 2026-12-16 (ALD-LIVE-11).
> - ALD-12 (Enquiry form add-on): 2.4.1 → 2.5.0. Restored to 2.4.1 on 2026-12-16 (ALD-REVERT-12).
> - ALD-13: Closed without an authorized production change.
> - ALD-14: Proposed; execution has no verified outcome.
>
> Verified changes 1. Restored changes 1. The change entries show the prior and proposed values, recorded result and evidence reference.
>
> **Edit allowance**
>
> 35 of 120 included minutes are reserved by approved or completed content work. 85 remain in this period. Restoration time is included in the applicable reservation. Extra work needs a separate quote.
>
> **Your next decision**
>
> Review these unresolved checks with the site owner: synthetic enquiry form, defensive health check. Agree the next check before scheduling related work. Please reply with the ticket or observation reference if you want us to check anything in this report.
>
> Alder Website Care

## Documents rendered for human handoff

The offer and closing handoff were rendered for owner review. The invoice cover was rendered after the engine returned a complete issued PDF from its stand-in printer. A production owner shares these documents through the approved private route.

### Care plan for alder-dental.example

> Hello,
>
> Here is the proposed scope for alder-dental.example. For one commissioned calendar month we review backup and restore evidence, the agreed public checks, certificate and domain dates, one designated form and the agreed pages. The month includes 120 minutes of small content edits. Each production change needs your approval for the exact change, window and rollback. You keep control of production and hosting.
>
> The fixed fee is ₹5,500 for that month. We bill once the report has been handed over and the handoff calendar month has closed. Payment is due 10 days from invoice issue. We agree each term in writing and discuss a new quote before doing any extra work.
>
> Hosting and licence purchases, new pages or functionality, migrations, redesigns, checkout changes, emergency cleanup and forensic investigation are outside this scope. The report records observations from the agreed checks. Please reply with the person authorized to approve changes and receive the report.
>
> Alder Website Care

### Closing handoff for alder-dental.example

> Hello,
>
> Please keep this handoff with the last care report for alder-dental.example.
>
> - Backup custody, last restore test and the change register are covered by handoff reference ALD-HANDOFF-01.
> - The monitoring stop or transfer is recorded under ALD-MONITOR-STOP.
> - Maintainer grants on the access inventory: 1. The account holder reviewed each revocation receipt against that list.
> - Pending work and final billing reconciliation are recorded under ALD-LEDGER-01.
>
> Please confirm you can open the backup and change register and reach the production and domain accounts from your own account. Keep payments, account recovery and any unresolved incident under your control. The next term would need a new agreement.
>
> Alder Website Care

### Website care invoice INV/2026-27/0001

> Hello,
>
> Invoice INV/2026-27/0001 was issued on 6 February 2027 for the website care report covering 1 December 2026 through 31 December 2026. The total is ₹5,500, due on 16 February 2027.
>
> The issued PDF has the billing and service details. Please quote the invoice number when asking about the amount or the agreed scope.
>
> Alder Website Care
