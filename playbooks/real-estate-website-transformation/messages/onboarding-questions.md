---
id: onboarding-questions
title: What we need to start
channel: email
audience: client
purpose: Sent when a broker agrees. Asks for the details the site shows and the listing sheet, in the broker's own format.
subject: "To start your site: five answers and your listing sheet"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

Thank you for going ahead. To start, please answer these five and attach your listing sheet.

1. The office phone and WhatsApp number the site should show, with the country code.
2. Where your office is, in the words buyers use, such as the road and the area. Never a home address.
3. Your RERA agent registration, exactly as the authority's register shows it, and the authority's name.
4. The address your site will live at, if you have one, such as www.yourfirm.in.
5. The address for our invoices to you, and your GSTIN if you are registered for GST.

The listing sheet is one row for each property you want on the site, with these columns: Ref, Project, Kind, Configuration, Carpet sqft, Price, Locality, City, Status, Possession, RERA, Needs RERA, Featured. Ref is a short name for the page such as gangapur-2bhk. Kind is apartment, villa, row_house, plot, office or shop, and Status is ready, under_construction or new_launch. Needs RERA is yes for anything under construction or newly launched.

Photos come later, and only ones you own. Before anything is built we read your registration and every registration on your sheet on the authority's register.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
