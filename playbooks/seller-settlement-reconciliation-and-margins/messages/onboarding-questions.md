---
id: onboarding-questions
title: Onboarding questions
channel: email
audience: client
purpose: Sent when a seller agrees. Asks four questions in the email itself and lists what to send first; the answers are read into the form, checked in code and confirmed by the owner.
subject: "Getting started: four questions and your first files"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To start, please reply to this email with an answer to each of these:

1. Who should receive the monthly report?
2. Which marketplace are your first files from, amazon or flipkart?
3. Do you claim input credit on the GST that the marketplace's fees carry, yes or no? Your CA will know.
4. Who files your GST returns?

Please also send:

- Your fee card as a spreadsheet: for each product, the marketplace's commission as a percentage (write 15, 15% or 15.5), the fixed fee, the shipping fee, the reverse shipping fee and the GST on fees as a percentage. A percentage we cannot read with certainty, such as 0.15 or fifteen, is asked about, never guessed.
- What one unit of each product costs you to land.
- For the month you would like first, the settlement report (flat file, version 2), the orders report, the returns report and your bank statement, each as you downloaded it. The bank statement should run to the tenth of the following month. Please leave out buyers' names and addresses; we do not need them and do not keep them.

We never ask for your login or your password. You export the files yourself.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
