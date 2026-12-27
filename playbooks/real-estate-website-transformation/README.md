# Real estate website desk

A desk that rebuilds a broker's or small developer's website from their own listing sheet and keeps it true each month. Every listing shows its RERA registration and the authority's website; a listing that needs one and has none is held back. Every word is approved by a person before it goes on a site, and the checks refuse promised returns and "RERA approved" in English and Hindi. Each version is checked before it is handed over as a folder and a zip, with what changed and the old site beside the new, measured the same way. Enquiries from the site's form are sorted hot, warm or cold in code and passed on the same day. Nothing is ever put online by the desk.

## What runs

- `find-brokers` (weekly): the desk lead records brokers from their own pages and the register of agents; one note to each, approved by you.
- `broker-replies`: reads each answer, qualifies it in code, prepares the proposal and the onboarding questions, and stores the answers once you confirm them.
- `take-listings`: reads the broker's listing sheet with the layout you confirmed; a sheet that does not fit is refused whole and the broker is told why.
- `make-site`: makes the site's record in code from the broker and their accepted listings, has the copywriter draft the first words in English and Hindi (proposed, never approved), builds and checks it, and sends the broker the words to read.
- `take-walkthrough`: reads the broker's room sheet and photos for one listing; a way to a room that is not there or a place off the photo is refused whole, and the broker is told which row. Each photo goes into the library as theirs, for the web only. The remade site then has a walkthrough page beside the listing: rooms in order, ways between them on each photo, the floor plan with each room on it, the registration, all as plain links that work offline, with the keyboard, a tap, or no script.
- `measure-old`: measures the broker's present site from a saved page, never fetched.
- `hand-over` (the main workflow): builds again, hands over only a version with nothing that stops it, and sends the zip with what changed and the before and after. A site unchanged since its handover is not handed over again.
- `enquiry-in`: an enquiry from a site's form, sorted and recorded once, with the alert waiting for your approval.
- `monthly-billing`: the build fee once and the monthly care, part months as you chose.

## What the owner does on the screen

Confirms how a broker's sheet is read and accepts it (Client files), approves the words and sets where the form sends (Websites), and approves every message. The playbook's agents cannot approve words, change the form's address, go back to an earlier version or archive a site.

## What it does not do

Upload a site, buy a domain or touch DNS; give legal advice on advertisements; write a word the broker did not approve; take photos the broker does not own; call buyers; make a 3D or 360 capture. A walkthrough here is the broker's own flat photos joined room to room; a walk you can turn around in needs a 360 camera or a capture service, which this playbook does not have.

## The scenarios

`the-story` (a broker from first note to first invoice, with a real site built and handed over), `registration-missing`, `banned-words` and `same-sheet-twice`. Their correspondence is in `docs/verification/playbooks/real-estate-website-transformation/`.
