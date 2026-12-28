---
id: first-note
title: First note about the monthly sales review
channel: email
audience: prospect
purpose: Ask a business with a published work address if it has a recurring sales spreadsheet to simplify.
subject: A question about {{ fields.business_name }}'s monthly sales review
approval: always
variables: [fields, params]
---
Hello {{ fields.business_name }} team,

I found your business through {{ fields.lead_source }}. I build sales review workbooks for shops and distributors. If somebody on your team rebuilds the same spreadsheet every month, I can show you a short example of a category view with sales, returns and a check against the month's close totals.

If that would be useful, please reply with the decision your team needs to make at the review. A description of the export is enough for the first conversation. Please keep account or transaction details out of this reply.

{{ params.desk_name }}

If you'd prefer no further contact, reply “stop”.
