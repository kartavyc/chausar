---
id: staff-script
title: Staff voice callback script
channel: in_app
audience: owner
purpose: Provide a brief private script after a single reviewed release.
subject: "Staff callback script for {{ fields.label }}"
approval: never
variables: [fields]
---
Open the provider log for this release. Check the caller, current consent, caller-local time, suppression and prior attempts before dialling. Skip voicemail during this pilot.

“Hello, this is [your first name] from [business name]. May I check I have the right person, and is now a convenient time to speak? I’m returning the callback you requested.”

If the recipient says the number is wrong or asks to stop, end the call politely and update provider suppression and the caller register. For a genuine enquiry, ask what they wanted help with and explain the next step using the business’s approved information. Save the provider event and cite a separate approved register entry for any confirmed quote or booking.
