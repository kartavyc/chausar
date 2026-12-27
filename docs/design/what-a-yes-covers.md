# What a yes covers

The fifth safety review (34, 32, the invoice) found one fault in three places: what a person reads
before saying yes, what that yes is tied to, and what then runs were three separate things in the
code. A template left that was never on the screen; an invoice could change between the question and
the yes; `Facts.content` was voluntary and nothing noticed when it was missing. This page makes them
one thing.

## The rule

1. **An operation says what a person reads, as data, once.** `Facts.shown` is a list of `Shown
   { label, text, before }`: the exact text that leaves (a template filled in, never its name), who it
   reaches, amounts with their lines, the record's name, what changes from what to what, files with
   names and sizes. It is made by `Op::shows(..)` (or `shows_in` when it needs a lookup), apart from
   `facts`, so the registry can see which operations have it. The same function that builds what
   leaves should build what is shown; the module's tests check that they are equal.
2. **The kernel ties the yes to exactly that.** `Facts.bound` is a hash the kernel makes from the
   tool, the effect, the whole input, every `shown` text in full, and the stamps of the records the
   input names (3). No module supplies it. A module's own `content` hash may still be added, never
   instead.
3. **Safe when somebody forgets: record stamps.** For every id in the input (any string field that is
   an id, at any depth), the kernel finds the row in this workspace that has it and stamps it: its name
   and a hash of every column except bookkeeping (times touched, counters, versions, sequence numbers),
   which change by themselves and would take a yes back for nothing. A module may answer instead
   (`Module::stamp`): business stamps a record field by field, an invoice's lines one by one. A changed
   record takes the yes back and says which field went from what to what, even when the operation
   said nothing.
4. **What a yes answers is named.** `approvals.answer` carries `seen`, the `bound` that was on the
   screen. When the kernel's `bound` now differs, or `seen` is not the one stored, nothing runs: the
   request is brought up to date and the answer is "This has changed since you opened it", with the new
   version. This holds for an old screen, a second device, an old notification. The approved call is
   bound again just before it runs; any difference fails it with `changed`. After that refusal the
   screen keeps its buttons off until the new version has been on it for a moment (`READ_MS`), so the
   second press of a double click cannot answer it unread, and the answer names the version that was
   read (finding 58).
5. **Operations whose input is everything** say so: `Op::input_says("why")`. Their input is shown in
   words by the kernel and is bound like any other. An operation with neither gets the same words from
   the kernel (nothing hidden) and fails the registry test. Lines made from the input are marked
   `written`: screens show them apart, under "As written by whoever asks", with the label as written
   and never translated, so no label an agent picks passes for one of Chausar's own lines. A field
   whose name says it is a secret (by its words: `X-Token-Data`, not `secretary_notes`) is not shown,
   and the line says so and how much it is (finding 58).
6. **Text that hides.** The kernel marks `shown` text with hidden characters, right-to-left marks,
   lookalike spaces or long blank runs: it adds `display` with them made visible (`[U+202E]`, `[340
   empty lines]`) and a `warning` in words. The binding covers the original text. Screens shorten long
   text with "Show all of it"; the binding covers all of it.
7. **Standing permissions** ("allow this from now on") are said in full from their scope: tools,
   agents, every recipient, every record by name, the limits. What is said is what `policy::decide`
   matches; nothing is matched that is not said.
8. **Yeses waiting in an older database** were asked under the old rule: they have no `bound`. A
   pending one is brought up to date when it is answered (so it is asked again, with the new words); an
   approved one that has not run yet fails with `changed` and the agent asks again. None runs silently.

9. **"All of it" takes what was shown, or nothing.** Emptying the trash, deleting for good, moving
   a folder to the trash, removing conversations and forgetting a person list what goes
   (`shown::all_of`): the count and total size, then every item by name with its size, grouped by
   who put it there with a count per group (an agent or a workflow is named as one). What the owner
   or a teammate made or put there comes first (a file an agent trashed says "made by you"), and a
   folder says how many files it holds. Every item is named, up to `shown::MOST` (300); the card
   scrolls. Past that nothing is asked: the call is refused with the advice to do it in parts, so
   "and N more" never hides anything (safety review six, finding 54). The count carries a digest over
   every id and version. What was added,
   changed or taken out after the question is never deleted on that yes: **the yes is refused as
   changed** (at the answer, with the new list, and again in the transaction that deletes,
   `shown::hold_to_all`), rather than deleting the bound part. A yes that did not list them is
   refused too. Outside a yes (Chausar's own jobs, such as careers forgetting a file) nothing is
   held.
10. **Only fields the operation knows.** A top-level input field the operation's schema does not
   declare is refused by name before anything is asked (`shape::check`), so nothing can ride along
   unread. An operation that declares no fields at all takes free JSON and shows it in words. A
   question tied to more records than `shown::MOST` is refused, never tied to fewer than it names
   (`shown::bind`; safety review six, finding 52).
11. **What the customer reads, the owner reads first.** Issuing, voiding or crediting an invoice,
   and sending an offer, show everything the customer's copy prints: from whom, number and dates,
   both tax ids, place of supply, reason, the customer's name and addresses, the notes and the terms
   (`business::yes::printed`). A test reads the printed page word by word against the question.

## One component on every screen

`ui/src/features/approvals/shown.tsx` shows `facts.shown` and nothing else decides it: approval card,
phone, chat card, Home. Everything that leaves this computer is on the card without "more details";
"more details" keeps only the raw call. The look is unchanged.

## The test

`crates/engine/tests/what_a_yes_covers.rs` goes through the whole registry: every operation that can
ask (an agent may call it, and its effect is Act or above or it has a facts function that can raise
it) has `shows`, `shows_in` or `shows_or`, or `input_says` with a reason. Those not done yet are
named in `STILL_OPEN`, which can only shrink: the test fails for an asking operation in neither state
and for a listed name that is done or unknown. Until one is off the list, its question ends with
"These details are what the agent wrote, not read from your records."

A reader that cannot read (record gone, not a draft any more, lines or a file unreadable) refuses the
call with the reason (`shows_or`); one that gives back nothing refuses too. Nothing is asked with less
than it was to show.

## Operations

What is read, and what the yes is bound to. "Stamps" are the records the input names (3); every
yes is also bound to the tool, effect, input and the facts' who, content, account, amount and place.
A yes is compared when answered (`seen`) and again in the transaction that acts (`hold_to_yes`) or
when the approved call runs.

| Operation | Shown (read from) | Bound to |
|---|---|---|
| money.invoice_issue | Customer by name, every line (qty, unit, total, tax, discount), tax, total, issue date, due date, the number it would take (the draft, the series), and all the copy prints (rule 11) | Shown, the invoice's stamp field by field; held in the issuing transaction; the owner's Issue button sends the version on screen |
| money.invoice_void | Invoice number, customer, tax, total, paid so far, reason, and all the copy prints (rule 11) | Shown, the invoice's stamp; held in the voiding transaction |
| money.credit_note_issue | Invoice number, customer, tax, total, paid so far, amount before tax or "everything not yet credited", reason, and all the invoice prints (rule 11) | Shown, the invoice's stamp; held in the issuing transaction |
| inbox.send | To (address, channel, group chat), From (account), subject, template with each value, the words, every file with name and size (the draft, the conversation, the files) | Shown with each file's sha256, the draft's stamp, the content hash of what leaves |
| inbox.follow_up | As inbox.send, and When (a time, or "N hours after it is set, unless they reply first") | Shown; the later send runs under the yes only if every line it shows was shown |
| outreach.approve, approve_many, start | A template's filled text, To, From, When (outreach engineer, e04cd36) | Shown, stamps |
| market.install | What installs and what comes along, each with publisher, source and what it may do (market engineer) | Shown, stamps |
| permissions.save | Name, the rule in full (tools by title, for, to, through, about, limits, ends), before and after for a change, switched on | Shown, the old rule's stamp |
| permissions.remove | The rule in full | Shown, the rule's stamp |
| files.empty_trash, files.purge, files.remove | All of it (rule 9): count, total size, every file with size and when it went to the trash, grouped by who put it there, what a person made first, each folder with its count; all named up to 300, refused above | Digest over every file's id and version; held in the deleting transaction (one transaction for the whole trash) |
| inbox.forget_threads | All of it: every conversation by person, address and channel, with its messages and follow-ups; what stays | Digest over every message and follow-up id; held in the removing transaction |
| privacy.forget | All of it: every record, address and published copy that goes; what stays (the law's part of issued invoices, a one-way fingerprint) | Digest over every item and record stamp; held in the forgetting transaction (Kernel::forget_held) |
| objects.erase_fields | All of it: every record by title, and the fields | Digest over every record's stamp; held in the erasing transaction |
| objects.merge | All of it: the record kept, each duplicate, every record that moves over; that it can be undone | Digest over every record's stamp; held in the merging transaction |
| money.offer_send | Offer number (or the next one), customer, every line, tax, total; that the message itself goes from the inbox | Shown, the offer's stamp; held in the transaction |
| money.refund_record | The payment (amount, from whom), the amount paid back exactly, the invoice; that Chausar does not move money | Shown, the payment's stamp; held in the transaction |
| connections.remove | Account, service, what it could do (scopes), what goes | Shown |
| mcp.remove | Server, every tool agents lose (all of it), what goes | Shown, the digest over the tools |
| market.update, market.rollback | The package, publisher and source, the version from and to (with its content hash), what the new version may do | Shown, the content hash |
| market.remove | The package, everything it made (all of it), what needs it | Shown, the digest over what it made |
| outreach.revise, outreach.skip | Off the list without words of their own: neither sends. Revise takes back the message's approval, so what goes still needs a yes over its full words (outreach.approve); skip holds a message back. Both are tied to the step's fingerprint in `content` | Content (the step's fingerprint) |
| terminals.run, terminals.open | The whole command line, the folder, how it runs (confined, widened, as you) and what it may reach with the reason; every file the line names or starts, read from the folder (a script, makefile, `package.json` script, what a shell script starts in turn, code written on the line) with a script's text, and a plain "This can start other programs that are not shown" with the reasons for what could not be followed (`$`, wildcards, pipes into a shell, `make`, modules) | Shown with each file's sha256; read again right before the process starts, and a changed file refuses it with what changed, from what to what. A line that changes the folder, the search path, variables, functions, aliases or where a script is read from (`cd`, `PATH=`, `export`, `eval`, here-documents, a folder flag) is followed exactly when it is a plain `cd` or one folder flag, and otherwise everything after it is said as not known and no file is named for it; where something is not known and the command reaches the internet or other folders, that is the first thing read. Every file in the folder the command runs in is tied to the yes too (a "Folder contents" digest), so a rewrite anywhere there takes it back |
| computer.send | The app and window, what is pressed or typed, the text that leaves, who it reaches (fields named To, Cc, Email...), every other field, the static text near the control, and what could not be read ("It is not known what this will send") | Shown; read again right before the press (or against what the call began with when nobody was asked) |
| agents.create, agents.update, agents.import | The agent's level, what it may use, its skills, internet, folders, browser profile, AI account, budget, plan-first, notices and its role, description, personality and instructions whole, as they would be kept (`profile_of`, `patched`, `imported`); on an update each change from what to what, with "It may do more than now" and the widening ones first; on an import what was changed to keep it safe and each skill's text, waiting for acceptance | Input, stamps of every id in it |
| plans.activate, plans.resume (screens only, the owner's; asked in their own window, not by an approval) | Every part by name, whole, as the operation that makes it would show it: an agent with all its settings, a routine's and a task's words, a workflow's steps, what a dashboard shows, a playbook with its own install list; for each when it starts and what it may do by itself; the standing permissions that hold for this work, in full; hidden characters made visible. Going on: the same for what is there now, old words beside new ones | `fingerprint`, a hash over the plan's version, every part's input and every line shown. Compared when the yes arrives, and a routine's hash again right before it is started: when an agent rewrote it meanwhile, nothing starts and all of it is taken back. The button waits until the list has been on the screen for `READ_MS`, again after every change |
| routines.save, routines.resume, routines.run_now | Name, when it runs and what happens with missed times, what it looks at first and when it goes on, which agent, the whole of what it is asked, the workflow with its live steps or what the operation itself would show, whether it tells you; on a change each line from what to what; what starts after the yes and what still asks (`workflows/src/ops/yes.rs`) | Shown, the routine's hash |
| workflows.publish | The version and who wrote it, what starts it, every step with its settings whole, what changed since the live version, what still asks | Shown, the version's hash |
| workflows.run, workflows.run_retry | The steps of the version that would run, what it is given, where it begins and stops; for a failed run where it goes on and why it had stopped | Shown, the workflow's or run's stamp |
| workflows.http | Host, whole address with its query, method, headers, names of saved secrets, everything it sends | Shown |
| calendar.book, calendar.move, calendar.cancel | The event, when (from when to when for a move), which calendar and account, place and description, every guest by address and name, whether they are written to, and what else is at that time | Shown, the event's content |
| money.offer_accept, money.payment_step, money.recurring_save, money.recurring_step, money.recurring_run | The customer, each line with its tax, the total, the invoices a payment settles, how often and until when; on a change each line from what to what; each draft that would be made now; what follows | Shown, the document's stamp |
| objects.act, insights.act | The button and record, or why it was suggested, then what the operation behind it would show on its own | Shown, the exact operation and input |
| objects.type_save, objects.unmerge | Each field, state and button that is new, changed or goes; who comes back from a merge, what moves back with it and what stays | Shown, the type's version or the record's stamp |
| agents.resume | The agent by name, every setting it works with (level, tools, skills, internet, folders, budget, instructions whole), and the conversations whose waiting work starts at once; refused when it is not paused | Shown, the agent's stamp |
| memory.forget | The memory whole, what it answers, who knows it, where it came from, the conversations whose summaries are cleared with it, how many messages still say it, that it cannot come back | Shown, the memory's stamp |
| runs.own_tool | The program, the work and conversation it asks in, the whole command, each file it names with size and sha256, the words it writes from what to what, whether Chausar holds it, the request as sent with secrets left out; refused unless the asking run is the agent's own and still working | Shown with each file's sha256 |
| dashboards.publish | Every name and number on the page that leaves (from the very HTML published), who can read it, links already open, what is not shared; refused when the page is not the one previewed | Shown, the page's content hash |
| dashboards.schedule, dashboards.alert_save | How often its numbers are kept now and from the yes, each figure kept, each alert it may raise; an alert's line in words, from what to what on a change, when it is looked at; an alert of another dashboard is refused | Shown, the dashboard's stamp |
| files.write | The place, its bytes by size and sha256, the words whole (from what to what when the file is there), the size and version it replaces, the note kept with it, that the old version is kept; refused when expect_version no longer holds | Shown with the sha256 of the bytes and the old version |
| terminals.input | The terminal by title, its folder, what it runs, who opened it, what it can reach, and every key, with Enter, Tab, Ctrl and arrows named; refused for an ended terminal. What it shows is not part of the question | Shown, the terminal's stamp |
| playbooks.remove | Every part that goes, by kind and name, archived or removed, those a person changed since first; the record types that stay with their records; that the parts go newest first | The digest over every part and how it looks now; held before the first part is taken away (`hold_to_all`) |
| playbooks.resume | Every part not made yet, by kind and name, and in full as the install would show it (an agent's level, tools and instructions; a routine's times and what it does; a workflow's steps; a rule's words); that all is made switched off | Shown, the fingerprint of the playbook's files and answers |
| content.transcribe | The recording by name, size and sha256, its length, the language, who does it (whisper.cpp here, or OpenAI with what is sent), the price from the recording's own length (and the length the agent gave when it differs), the project whose captions it replaces and how many | Shown with the recording's sha256; the price and file hash in `Facts` |
| connections.start | The service, what it lets Chausar do, what it is granted, what it costs, where its key goes (an address other than the service's own first), how it signs in, every value filled in with secrets never repeated, whether it connects at once | Shown |
| content.generate | Who makes it and the model, what is made, the whole prompt, each file sent along by name, size and sha256, how many, shape, length, voice, where the request goes, the price and how it was worked out, where the result goes; refused when no connected provider can make it | Shown with each file's sha256; the price and the request's hash in `Facts` |
| consent.record | Who by address and record, agreed or refused, to what, on which channel, their words whole (marked as the agent's), where and by whom they were said, that Chausar did not compare them with a message, what may be sent from then on | Shown |
| The 122 in STILL_OPEN | Input in words, ended by the sentence that the agent wrote it | Input, stamps of every id in it |

Whether a question stays open while what it asks about changes: no question ever runs on a changed
subject. A pending question is brought up to date when a yes arrives for an older version, and the
owner reads the new one ("This has changed since you opened it"). That holds for agents.*,
connections.*, mcp.add and remove, permissions.*, outreach limits and rules, market.rollback and the
playbook steps, browser.pay and browser.publish, publishing a site and a yes from a paired phone,
since all of them answer through approvals.answer with `seen`. Those still on the list are bound to
their input and the stamps of the records it names, not yet to words read from their own records.

### What waits until after 20 December

The 122 names still in STILL_OPEN, in the order to do them.

**Can harm: do first.** They send, pay, publish, run something, act on another site or app, delete,
or set a standing rule that does those later.
browser.click, browser.dialog, browser.drag, browser.press, browser.replay, browser.select,
browser.type, browser.upload, careers.candidate_erase, computer.click, computer.key,
computer.launch, computer.press, computer.set_value, computer.type.

**Only read, or can be undone.**
agents.duplicate, agents.restore, briefings.end_of_day, briefings.home, briefings.today,
browser.ask_person, browser.back, browser.close, browser.forward, browser.hover, browser.navigate,
browser.open, browser.reload, browser.scroll, careers.role_add, careers.signal_add, careers.sources_add,
computer.hand_over, computer.release, computer.scroll, dashboards.agent_work, dashboards.ai_usage,
dashboards.alerts, dashboards.archive, dashboards.comment, dashboards.comments, dashboards.conversion,
dashboards.data, dashboards.draft, dashboards.export, dashboards.from_template, dashboards.get,
dashboards.hold, dashboards.list, dashboards.margins, dashboards.publish_preview, dashboards.restore,
dashboards.save, dashboards.snapshot, dashboards.snapshots, dashboards.templates, dashboards.unpublish,
dashboards.versions, dashboards.workflow_health, documents.make, files.copy, files.git_commit,
files.mkdir, files.move, insights.dismiss, insights.list, insights.resolve, insights.scan,
mcp.get_prompt, mcp.prompts, mcp.read_resource, mcp.resources, mcp.test, money.bank_confirm,
money.bank_ignore, money.bank_import, money.bank_lines, money.bank_suggest, money.customer_economics,
money.expense_record, money.forecast, money.goal, money.goal_save, money.invoice_create,
money.invoice_update, money.offer_save, money.offer_step, money.order_create, money.order_step,
money.payment_record, money.price, money.profit_by_customer, money.receivables, money.recurring_revenue,
money.render, money.summary, money.tax_suggest, money.unit_economics, objects.archive, objects.create,
objects.export, objects.get, objects.history, objects.import, objects.link, objects.move, objects.query,
objects.related, objects.restore, objects.type_get, objects.types, objects.unlink, objects.update,
outreach.pause, outreach.stop, playbooks.pause, privacy.export, privacy.forget_preview, terminals.close,
terminals.stop, watches.list, workspaces.update.

## The last look is right before the act (finding 50)

A yes is held to what it was about in the first transaction of the call. An act outside Chausar's own data comes
before that transaction, and may change the very thing the yes was about: pressing "Place order" changes the tab. So:

- `Ctx::external` holds the yes in the transaction that begins the receipt. Nothing is begun when it fails.
- An act that has no receipt (a click, a key in a window, an address) calls `Ctx::before_acting` right before it.
- After that the yes is spent: what the act changes is never read as "changed, so nothing was done".

## What a standing permission covers

A rule that names a tool covers what that tool usually does, by its own declaration. When the input of a call makes it do
more (a web call that carries data out, a calendar entry that invites people), the rule covers it only when `scope.effects`
names that, or, for spending, when it has a limit in money. Deleting and changing what Chausar may do stay as they were.
The question for such a rule says what still asks. `policy.rs: may_judge`; tests in `crates/kernel/tests/place.rs`.

A payment on somebody else's web page (`Facts.quoted`, set by `browser.pay`) is never covered by any rule, whether or not
it names the shop: a page can show a person more than any reading of it finds (safety findings 76 and 81), so only a person
can tell what it costs. It is asked every time, "always allow" is refused for it, and the amount is not stated as a fact.
What Chausar works out itself, such as a provider's own amount, stays under limits. `policy.rs: within`.
