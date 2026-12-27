---
id: list-csv
title: "The list as a sheet"
channel: email
audience: client
purpose: "The rows of a list written as comma separated lines for the spreadsheet file that goes with the covering letter. It is rendered by a workflow and never sent as it is."
subject: "List {{ fields.name }}"
approval: always
variables: [fields, params, rows]
---
Company,Website,City,Size,Role,Kind of contact point,Contact point,Page it was found on,Date found,Site rules looked at on,What the verifier said,Why it fits
{{#each rows}}"{{ item.fields.company }}","{{ item.fields.website? }}","{{ item.fields.city? }}","{{ item.fields.size_band? }}","{{ item.fields.role? }}","{{ item.fields.contact_kind }}","{{ item.fields.contact? }}","{{ item.fields.source_url }}","{{ date(item.fields.found_on) }}","{{ date(item.fields.terms_checked_on) }}","{{ item.fields.verifier_status }}","{{ item.fields.fit_reason? }}"
{{/each}}
