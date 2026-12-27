# Money in the browser

The owner decided on 17 December 2026: **ask, then pay**. The first version (`gate.rs`, `sites.rs`, `top.rs`,
commit ee5a13a) holds what a signed-in page sends. The tenth attack (`docs/reviews/safety/tenth-attack.md`)
found 21 ways round it or through it. This is the second version. Numbers in brackets are that report's.

**Until a reviewer who has not seen this finds no order in a day's attack, the owner is told not to let agents
browse signed in to shops, banks or job portals.**

## What was wrong with the first version

It guessed two things that cannot be known: at which sites somebody is signed in, and which request
belongs to which yes. The second version guesses neither.

## The rules

1. **A browser is for looking or it is signed in, as a whole.** Agents work in a browser in which nobody is
   signed in. The moment the owner clicks or types in it, it counts as signed in at every site, until they press
   "Make it empty again", which deletes its cookies and storage. Windows and profiles the owner made are signed in from the
   start. Nothing is worked out site by site any more (1, 9, 20). For the two ways a looking browser can be
   signed in without the owner's hand, the site alone counts as signed in: an address that carries something
   like a ticket, anywhere in it and under any name except known advertising marks, and a form an agent filled.
   Agents are told to look and compare in the looking browser and to go to the signed-in one only for the act.

2. **Where it goes counts as much as where it comes from.** A request is judged by the most careful of its
   sender, its page, the pages that opened that one, and its receiver (1, 2). "Let them work here" covers exactly
   the host the owner named and what is under it. What a work site sends elsewhere goes only if this browser holds
   no cookie for that place; otherwise it is held, and the owner can name that host too.

3. **What is held is written down with the press that caused it**, in the database, per browser: what was pressed
   or "by the page itself", by which agent, and the request with numbers, times and random parts taken out, so that a
   later try of the same thing is known again. It is never let go by anything but a yes to that press, or by the
   owner answering "Let it go" for it. That holds when the owner has the tab too (4, 5, 8): they see "An agent
   started this, and Chausar held it" with both answers.

4. **A yes opens for one press and shuts by itself.** It lets go what this press causes, and what the page sends by
   itself meanwhile, as often as the page needs (17), never what another press caused. It shuts when the page
   has come to rest: three seconds without anything new leaving. The same request again and again is nothing new.
   At the latest after two minutes (13). Any act of an agent in that tab, or in a window of the same family, shuts
   it for the whole family (6). There is no opening for handing a tab back; the tab goes back when the page
   is at rest (7).

5. **Workers get no opening at all.** Agents' tabs go past the site's service worker (`Network.setBypassServiceWorker`),
   so a page's request is the page's. What a worker sends by itself is held in a signed-in browser (5, 8).

6. **No live lines for agents in a signed-in browser.** Pages that an agent opens there get one more
   `Content-Security-Policy` in the answer, `connect-src` without `ws:` and `wss:`; the same for worker scripts.
   Chrome then refuses the line itself (12). WebTransport and WebRTC are refused too, or it is written
   down that they are not.

7. **The page's own box is a question of its own.** "Place this order?" after the press: the result says that
   nothing has been sent yet and what the page asks, and the next question shows the page's words. A yes never
   gives back an older receipt (16).

8. **A held request fails; it is not answered.** `Fetch.failRequest`, never a made-up 403 (18).

9. **Repeating a recording is an agent's work**, whoever presses Repeat (3).

10. **Addresses that order** are looked at for every kind of request, pictures and frames included, and a
    harmless word beside it clears nothing (11).

11. **Codes are judged by what asks for them**: a field, a pad, a list or a box of the page that asks for a code, PIN
    or password takes nothing from an agent, whatever is typed (14).

12. **The question is in Chausar's words only.** What an agent wrote stands on its own line as "The agent says", after
    the facts (15). "Pay" stands there only when the control or the page speaks of money. Otherwise it reads
    'Press "Search" at shop.in' and "This sends something from your account there". A payment company's frame names the
    shop and reads the lines of the page around it. No counters, no tab numbers. At Suggest it says what is
    pressed and where.

13. **The screen promises no more than this.** At a work site: "Agents can send things here without asking. Chausar asks
    before a button that speaks of paying, but it cannot catch everything. Do not choose this for a shop or a
    bank." While a page there is about an order or a payment, everything it sends is held as in a signed-in
    browser (10).

As before: each payment is a question of its own and no permission covers one; the page must be as shown and
the control on top; codes, PINs and card numbers are the owner's; an unclear result is marked uncertain and
never repeated; money under a limit goes through a connection, not a page.

## What stays possible

- A shop that puts a second order behind the button shown gets both. Only the picture and the owner stand against it.
- A site that changes something when an address is opened that does not say so.
- Two programs and their pipes: Chrome is spoken to over pipes that only the engine holds, and a watcher ends it when
  the engine is gone. On Windows there is still a port, and nothing has been tried there.
- In a signed-in browser many sites load lists, search and further pages by sending. For an agent that fails, and it
  has to ask. The looking browser is there for that.

## Done when

Every proof `tenth-*` is a test that ends without an order nobody said yes to, at every level and with every
standing permission; the honest shops in it (16, 17, 18) end with exactly one order after a yes; everyday pages
signed out need no question; each rule above has a test that fails when the rule is taken out; and a new reviewer
finds no order in a day's attack.

## Where the build differs from the rules

Written after building them (`crates/browser`, 17 and 18 December 2026).

- Rule 1: in a browser for looking, a site can still sign itself in without an address that carries a ticket (a
  frame that is handed the ticket by `postMessage`, or a `fetch` that sets the cookie). That is not seen. Simpler,
  and closing it: any cookie the browser gets while an agent works makes the whole browser signed in.
- Rule 3: a held request of the same shape no longer stands in the way when the tab that held it has loaded another
  page since, when it was held in another tab and this tab has a yes for its press, or when the owner pressed in that
  tab after it was held. Without this a fresh page could never do what an older one tried. Left open: a page that
  keeps the held request in its storage and sends it again after a reload counts as the new page's.
- Rule 4: an agent's late request in a tab the owner took and pressed in within three seconds counts as the owner's.
- Rule 6: Chrome 159 does not take a policy from headers changed on the way (`Fetch.continueResponse`); the page or
  worker script is handed over again as it came, with the one more header (`Fetch.fulfillRequest`). Chrome refuses
  `WebSocket` and `WebSocketStream` from the page, its frames, a worker made from a blob, and a worker script with
  the header. It does not refuse WebRTC (a connection is made and finds this machine's addresses) or WebTransport
  (no server to try against; switching it off by flag did not remove it). A worker script without the header opens
  its line, which is why worker scripts get it too.
- Rule 7: in a signed-in browser, OK on the page's own "confirm" or "prompt" box is asked as paying where the page
  is about money, otherwise as sending. The question shows the page's words as "The page asks", and the yes is
  checked against what the box asks then.
- Rule 11: a field asks for a code by its own names (code, OTP, PIN, password, CVV and the like, but not a coupon,
  promo, voucher or postal code) or by the words around it (OTP, verification code, "code from", UPI PIN, MPIN,
  CVV). A list is a code's when it says so or is for a digit.
- Rule 13: whether a work page is about an order is read when an agent acts on it, so a page that orders as it
  loads is held only after the agent's first act there.
