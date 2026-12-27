# Websites: made from records, checked, handed over

A broker or a small developer pays the owner to replace a slow listing page with a site that brings enquiries. Chausar has to let the owner really deliver that: make the site, prove it is right, give it to the client's web person, and keep enquiries coming in after the handover. This page says how, and what it does not do yet.

## What a site is

A site is a record, not a page a model wrote. It lives in the `sites` module, a module of its own inside the content crate (as `voice` is), with its own tables, ops (`sites.*`) and forgetting.

- **The business:** name, phone, WhatsApp, email, office area, the agent's registration number and its authority's address, the state, the domain if there is one.
- **Listings:** title, project, kind, configuration, carpet area, price (Money, or "on request"), locality, status, possession date, the project's registration number and whether one is required, photos with their alt text, a floor plan, amenities. Photos are content library assets.
- **Texts:** every sentence the site shows that is not a fact from a record, keyed (`home.headline`, `listing.<id>.description`), in every language of the site. A model may propose texts and the order of sections; a person approves each one. Only approved texts are built.
- **Claims:** a testimonial, a figure ("200 families"), an award. Each names the record it comes from. Without one it is not shown, and a text that makes such a claim stops the handover.
- **Design and form settings** (below).

Code turns that into plain files: HTML per page and language, one CSS file, JPEG pictures in three widths (the WebP encoder at hand is lossless only, which makes photos heavier), `sitemap.xml`, `robots.txt`, a 404 page. No script runs on the site; JSON-LD is the only `<script>`. English and Hindi are built side by side (`/` and `/hi/`), with `lang` and `hreflang`. Facts the site shows (price, area, registration) are written by code from the record, in each language, so a model never writes a number.

## Four designs, from settings

`plain`, `ledger`, `courtyard` and `tower` differ in type, scale, spacing, layout and how listings are shown, not only in colour. Each takes the client's brand colour and adjusts it until text on it reaches 4.5 to 1. Fonts are the visitor's own system fonts, Devanagari included, so nothing is downloaded and a cheap phone shows text at once.

## Checks before anything is handed over

Run by code on the built files, after every build. A blocking finding stops the handover; a warning is shown.

- every link and anchor leads somewhere in the site; outside links are listed, never opened;
- the form posts somewhere that works after the handover, has labels, a required consent box and a trap field for robots;
- every picture has alt text, width and height; colour pairs reach 4.5 to 1; page weight on a phone stays under budget;
- headings in order, one `h1`, a skip link, `lang` on every page, no script but JSON-LD, valid structured data whose price is the record's;
- required facts: a listing whose record says a registration number is required and has none is held back, and said so;
- no invented claims (guarantees, returns, "approved", counts, testimonials without a source) in any language, and no leftover sample text.

**Before and after.** The client's old site, saved as files, is measured by the same function as the new one, so the comparison is like for like. What cannot be measured the same way (contrast of somebody else's CSS) is said, not guessed.

## Versions and handover

Each build is a version: the record as it was, the files (kept by their SHA-256 in `sites_files`) and the findings. Two versions can be compared in words and files; going back makes a new version from an older one. The handover is a folder in the workspace's Files and a zip with `HANDOVER.txt` for the client's web person (what to upload where, how the form works, how to test it, what changed since the last delivery). Handing over records which version went to whom.

## Enquiries after the handover

Static hosting has no server, so the form has to post somewhere. Three ways, and the site always has the third:

1. **The owner's own https address.** The form posts to `POST /f/{token}` on the owner's Chausar. That needs the owner's Chausar reachable at an https address they set; on a laptop that sleeps, enquiries are lost, so the check says so.
2. **The client's own form or mail service.** The form posts to an https address the client gives. Chausar cannot test that without sending, so the handover tells the web person to send one test.
3. **Links:** call, WhatsApp (`wa.me`) and email, which need nothing.

What an outsider can send in: at most 4 KB, ten known fields, each cut to its length, a few per hour from one address and a daily cap per site, a hidden trap field, a required consent box whose wording is stored with the enquiry. It is kept as outside text, marked so wherever an agent reads it, and is never an instruction. It raises the event `sites.enquiry`; nothing replies by itself.

## Looking never runs it

The preview serves a version's files from a short-lived link with `Content-Security-Policy: sandbox` (no scripts, a unique origin), `default-src 'none'`, pictures and style from the version only, and `form-action 'none'`, so the form cannot send from a preview. Only the version's own files are served, by name from its manifest, never by a path on disk.

## Putting it online

There is no hosting connection in Chausar today. The owner gives the zip to the client's web person. The smallest real connection would be an upload to the client's own hosting (SFTP to a cPanel account, or a Netlify deploy with a token), each as a connector with one `deploy` verb that is a Publish, run only after the owner's yes for that exact version. Until one exists, `sites.publish_targets` says so.

## Workspaces

Waking a moved workspace lists each site whose form accepts enquiries; forms arrive off unless the owner keeps them. Forgetting a person deletes their enquiries, scrubs them from records and texts, and deletes built versions that name them; copies already on the client's hosting are kept, and said so. Every table has its fate in the transfer plan.
