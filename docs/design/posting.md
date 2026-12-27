# Posting to social channels

Design by the connections engineer, accepted on 16 December 2026 with the decisions at the end. Nothing
is built. Nobody has read the platforms' current documentation yet; that comes first for each platform,
with source and date in `docs/research/`.

1. **A crate of its own, `crates/social`**, with accounts, posts and their lifecycle. Connections keep the
   sign-in and whose account it is (`connections.belongs`); that is checked at the moment of posting.
2. **Content hands over a copy**: piece, file and its hash, text, alt text, lines that must be there. A
   changed piece is a changed post and is asked again.
3. **Operations**: accounts and what each can post; schedule, move, cancel; the month; publish now; what
   to post today; "I posted it" with the link; what became of a post.
4. **The question shows the exact post**: account, time, text, alt text, file. A month is one question
   that shows every post in it.
5. **Once**: `ctx.external` with a key from post, file and account. An unknown outcome is looked up on the
   account where the platform allows it, otherwise the owner is asked; never posted again by itself. A
   restored copy posts nothing.
6. **Checked by code before posting**: ad disclosure, the platform's label for AI-made pictures, the
   client's own lines.
7. **Official APIs only**, one adapter each: check access, hand over the file, create, look up. Stand-ins
   refuse, are slow, and drop the answer after having posted.
8. **Instagram fetches the file from a public address**, as far as we know today. In this order: the
   platform's own upload if there is one; the owner's server; one link for this one post after a yes to
   exactly that file, ended after posting.
9. **Without an account it still works**: today's list with file and text ready to copy, and the owner's
   word that it was posted, shown as their word. Numbers only as the platform reports them, with the time.
10. **A calendar inside Content.**

Decisions: first the list and "I posted it", then Instagram and Facebook, then Google Business Profile,
LinkedIn, YouTube, X. Receipts stay the kernel's (`ctx.external`); no table of receipts of its own. The
studio engineer provides one function that returns the hand-over record.

The owner will have to register (to be confirmed against the documentation): a Meta app with review, access
to the Google Business Profile API, a LinkedIn app with a posting product, a Google OAuth client for
YouTube, an X developer app (posting is paid).
