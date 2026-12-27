---
id: verify-order
title: Match the order privately
channel: email
audience: client_customer
purpose: Request the minimum evidence to find an order without confirming it exists.
subject: A detail to help us find your order
approval: always
variables: [brand]
---
Hello,

Could you reply from the email address used at checkout and include the order reference from your confirmation email? That gives us what we need to look up your request. Please leave payment details and identity documents out of the reply.

Thank you,
{{ brand.brand_name }} support
