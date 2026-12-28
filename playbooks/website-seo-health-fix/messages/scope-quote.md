---
id: scope-quote
title: Website repair batch quote
channel: document
audience: client
purpose: Agree the checked routes, release responsibilities and terms before collection.
subject: "Search health work for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
The engagement covers one agreed set of URLs on {{ fields.site_root }}. Before work starts, we agree the exact URL manifest, the protected pages, which changes your platform permits, and the person who can restore the site if a release goes wrong.

We review crawl and source evidence, then give you an edit list showing the old value and the exact replacement on each affected page. Your authorized operator applies the approved edits after checking the backup and current values. We compare independent after captures with the approved list and show any item that remains open.

The fixed fee for the accepted batch is {{ money(params.batch_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We invoice after we privately hand over a verified batch with every approved change closed. Please reply with the scope, release operator and private handoff route you are accepting.

The retest measures page changes and any comparable lab or search-console observations. Search placement and enquiries remain outside the service outcome.
