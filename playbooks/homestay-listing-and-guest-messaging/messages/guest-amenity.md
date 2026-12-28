---
id: guest-amenity
title: Answer a question about a verified amenity
channel: email
audience: client_customer
purpose: Answer using a current host-verified fact for the property the guest contacted.
subject: Your question about the property
approval: always
variables: [claim]
---
Hello,

Thanks for checking before you travel. {{ claim }}

If there’s a particular detail you need to plan your stay, please reply here and ask us to check it.

The host
