---
id: proposal
title: Fixed fee and scope for one project
channel: document
audience: client
purpose: A written scope to share after a buyer asks about a review.
subject: "Scope for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
For {{ fields.business_name }}

We will review one project in the locations we agree. You get a dated shortlist, the source behind each row, a document checklist and questions to take to the programme office, lender or adviser. If a closing time or applicant condition cannot be confirmed, the row will say what to ask before you spend time preparing it.

The fee is {{ money(params.review_fee) }} for the completed review and checklist.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} The fee is for research and the handoff. The issuer or lender decides eligibility and funding, and the applicant or designated lender handles the application.

If you would like to proceed, tell us which project and locations to include.
