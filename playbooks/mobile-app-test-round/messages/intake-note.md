---
id: intake-note
title: Details to agree before the tester starts
channel: document
audience: client
purpose: Collect an exact matrix and agree safe access and custody.
subject: "Build and test matrix for {{ fields.app_label }}"
approval: always
variables: [fields, params]
---
Hello,

Please identify the version, build number and artifact reference for each platform. For each agreed device, tell us its model, OS version and whether it must be physical or can be an emulator or simulator. Give each flow an expected result and tell us on which devices to check it.

Confirm the staging or sandbox environment and flag any test OTPs, payment test mode, seed data or feature flags the tester will need. Please arrange access separately through your approved private channel. Keep credentials, card details, actual OTP values and real customer data out of the intake.

Who can resolve access blockers, and who can receive the report and redacted copies? Please agree the private route and custody period in writing.

Regards,
{{ params.desk_name }}
