---
id: workbook-handover
title: Reconciled workbook handover
channel: email
audience: client
purpose: Deliver the verified edition to the approved client mailbox and explain the next refresh.
subject: Sales workbook {{ handover.edition }} through {{ handover.through_month }}
approval: always
variables: [params, handover]
---
Hello,

Attached is sales workbook {{ handover.edition }} for {{ handover.business }}. It covers {{ handover.first_month }} through {{ handover.through_month }} and uses INR.

The workbook contains {{ handover.rows }} sales and return events. Each month's sale count, return count, gross sales and returns agrees exactly with the separate monthly close totals provided for this build. The Reconciliation tab shows both sides and the differences. Management information, unaudited.

Open Overview to compare months. On Categories, filter by month and category to investigate the change. Net sales means gross sales less returns. Sales and returns use their own posting dates and exclude GST.

{{ handover.refresh_owner }} owns the next refresh, due {{ handover.next_refresh }}. Follow the Refresh tab and keep using this edition if a new export fails validation. Please reply naming this edition after checking the workbook opens and the named operator can repeat the process.

{{ params.desk_name }}
