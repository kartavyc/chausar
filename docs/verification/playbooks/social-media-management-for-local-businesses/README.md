# Social media desk: what the check proves

The playbook `playbooks/social-media-management-for-local-businesses` passes its check with no errors and no warnings (`cargo test -p chausar-market --test social_media`). Its three scenarios run in one throwaway engine with the scripted model. The cafe, the salons, the clinic and every person are invented, and nothing left the machine. No account is connected: posts are done from the daily list by hand.

- `the-story.md`: a cafe found on its own page, from the first note to its invoice. The month has 12 posts and 1 extra; three of them have no usable picture, one is not said yes to, a changed offer and a reworded post take their yes back, and the report names every post under its reason. The invoice cannot be issued until the owner is asked about the three posts that were ours to do.
- `missing-information.md`: nothing is written without a picture of the shop's own, another shop's picture is refused, a clinic's post waits for its licensed reader, and words that promise a result are held.
- `same-pictures-twice.md`: the same pictures and the same calendar sent twice are recorded once.

The billing engine cannot carry a minus line, so the owner is asked to charge in full (and the note to the shop says why) or to hold the invoice and take the share off in Money. Nothing is issued before that answer.

Each protection is taken out once in `crates/market/tests/social_media.rs`, and the check must then fail.
