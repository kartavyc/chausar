# Real estate website desk: what the check proves, with pictures

The playbook `playbooks/real-estate-website-transformation` passes its check with no errors and no warnings (`cargo test -p chausar-market --test real_estate`). Its four scenarios run in one throwaway engine with the scripted model. The brokers, listings, registrations and addresses are invented, and nothing left the machine.

- `the-story.md`: a broker found on their own page gets nine messages. They are the first note, the proposal, the onboarding questions, the words to read, the handover with the zip and the before and after, a hot test enquiry, a second handover with the walkthrough of the Gangapur Road flat, and two invoices: the build, and 14 of 31 days of December's care.
- `registration-missing.md`: a broker without their own registration is not started. A listing sheet with columns missing is refused whole, with the reason sent to the broker. So is a room sheet with a way to a room that is not on it and a place off its photo.
- `banned-words.md`: a broker who asks for "assured returns" and "RERA approved" is disqualified and cannot be proposed to. The site engine still blocks the handover after a person approved those words: version 1 has 3 blocking findings.
- `same-sheet-twice.md`: the same listing sheet is read once, and the same walkthrough taken twice keeps two rooms, not four.

The two invoices of 2 January are issued in one run, in either order, so the record shows their numbers as N.

The story's site is real. `make-site` built it from the accepted listing sheet, and `hand-over` handed over version 2 as a zip of 18 pages in English and Hindi. Pathardi Greens was held back because its record needs a registration and has none. The pictures below are of the pages inside that zip, opened from its files. The test writes the zip when `CHAUSAR_SITE_OUT` is set. The pictures were taken with `ui/shots-re.mjs` in a scratch copy.

| | |
|---|---|
| Home, computer | ![](pictures/home-1440.png) |
| A listing with its registration and the authority's website | ![](pictures/listing-1440.png) |
| Contact and enquiry form | ![](pictures/contact-1440.png) |
| Listings, phone | ![](pictures/listings-390.png) |
| Home in Hindi, phone | ![](pictures/home-hi-390.png) |
| Walkthrough, computer: rooms in order, ways on the photo, the registration | ![](pictures/walkthrough-1440.png) |
| Walkthrough, the third room and the floor plan with each room on it | ![](pictures/walkthrough-plan-1440.png) |
| Walkthrough, phone | ![](pictures/walkthrough-390.png) |
| Walkthrough in Hindi, phone, the kitchen | ![](pictures/walkthrough-kitchen-hi-390.png) |

The walkthrough is a page beside the listing in the same folder: each room is a section and a link target, so it works offline, with Tab and Enter, with a tap, and with no script at all; with styles one room shows at a time, without them the rooms read in order. Its photos are the broker's own, taken into the content library for the web only; a staged or AI-made picture stops the handover. It is made of flat photos joined room to room. It is not a 3D capture: a walk you can turn around in needs a 360 camera or a capture service, which this desk does not have.

The photos in the story are drawn stand-ins of invented rooms, made by the content tests.

Not shown by the check:

- Photos on the listings other than the one with a walkthrough; those warn that they have no photos.
- A real upload by a broker's web person.
- An enquiry from a real visitor. The story's enquiry is a test enquiry, and its alert says so.
