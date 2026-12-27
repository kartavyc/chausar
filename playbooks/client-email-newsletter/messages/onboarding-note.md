---
id: onboarding-note
title: Start the agreed newsletter pilot
channel: email
audience: client
purpose: Ask the new client to confirm the sender profile before adding the first issue to the calendar.
subject: "What we need for {{ fields.business_name }}'s first edition"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

Please tell me which email platform account and From domain your first edition will use, who will approve the copy, and who can apply opt-outs or stop a queued campaign. I also need the business name and mailing address you want in the footer.

Please keep the raw subscriber list in your account. For the audience check we'll use stable contact keys and references to the original signups, plus any current opt-outs, hard bounces and complaints for that segment.

For the first brief, send me one story readers can use, the facts to check and one link they can act on. If you're announcing a service or event, include the terms, dates and any limits that belong next to the invitation.

{{ params.owner_name }}
{{ params.desk_name }}
