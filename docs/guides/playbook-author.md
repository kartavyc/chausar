# Writing a playbook: the task

You have been given a research note, `docs/research/businesses/<id>.md`, and asked to turn it into a playbook under `playbooks/<id>/`. This page tells you what to read, what to run, what to hand back and when to stop and ask. How each file works is in `docs/guides/playbooks.md`.

## Read first, in this order

1. `AGENTS.md`. The limits on your work: nothing real leaves this machine, invented people only, a throwaway `CODEX_HOME`, and commits that name their paths.
2. `docs/guides/playbooks.md`, these sections: "Writing one, in order", "What makes a service worth buying", "Working from a research note", "Test scenarios" and "What makes a playbook shallow".
3. The reference, `playbooks/overdue-payment-follow-up/`, and what it sends: `docs/verification/playbooks/overdue-payment-follow-up/the-story.md`. Read every message in the story. Yours should read as well.
4. Your research note, all of it. Before you write a file, say in two sentences who pays, for what, and why now.

## Minimums the check enforces

The check refuses a thin playbook (`too_shallow`). Plan for these from the start:

| File | At least |
|---|---|
| `playbook.yaml` | 3 sources |
| `business.yaml` | 2 customer signals, 1 `not_for`, 1 alternative, 2 deliverables, 1 exclusion, 4 assumptions, 3 formulas, 2 limits (each with a source) |
| `objects.yaml` | 2 types |
| `sales.yaml` | 2 channels (each with a limit), 3 research steps, 3 qualification rules, 1 disqualifying rule, 3 sales stages, 4 onboarding questions, 1 retention and 1 upsell play |
| `team.yaml` | 2 agents, each with 2 responsibilities, 1 "never" rule, and instructions that say how to work, what to check, when to stop and what good looks like |
| `delivery.yaml` | 4 steps, 3 checks (2 of them rules), 2 kinds of evidence, 4 exceptions, 4 first-delivery steps |
| `measure.yaml` | 4 metrics, 1 dashboard, 2 improvement loops |
| Folders | 4 messages, 1 sample at full length, 3 scenarios (`normal`, `missing_information`, `duplicate`) |

## The commands

```
export CARGO_TARGET_DIR=$PWD/target-<you> CODEX_HOME=$(mktemp -d)
cargo run -q -p chausar-cli -- playbook check playbooks/<id>           # problems by file and line
cargo run -q -p chausar-cli -- playbook check playbooks/<id> --json    # also the correspondence
cargo test -p chausar-market                                           # nothing of yours broke the engine
```

Run the check after each group of files in the writing order. It reports in three waves, and each wave hides the next:

1. **Shape.** A missing or unknown field stops loading, so these come one at a time. Fix them and run again.
2. **Rules.** Everything consistent-or-not, all at once. Fix the earliest file first. One wrong type or message causes errors in every file that uses it.
3. **Scenarios.** What happened when the playbook ran. Read the first failure only; later ones usually follow from it.

## Things that cost the trial author time

- **The offer says that GST comes on top.** After the price: `{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}`. Fourteen offers had left it out, and the bill then added 18 percent nobody had agreed to.
- **No prices in text.** Competitor prices from the note cannot appear in `business.yaml` (`states_price`). Name the source instead, for example "see the slottwise source", and put the figures in that source's `supports`.
- **Quote text in flow mappings.** In `{intent: x, summary: a, b}`, the comma starts a new key. Write `summary: "a, b"`.
- **Each reply is read twice, and both readings are scripted.** Outreach reads it first: script that with `when: "- not_now:"` and `data: {intent, summary, asks_to_stop}`, where `intent` is from outreach's own list (`interested`, `not_now`, `not_interested`, `wrong_person`, `question`, `other`). Your workflow's `classify` reads it second, with `when: Say what they mean`, and the intent comes from your list. Give both the reply's step number.
- **Agent steps in a run a reply started** are scripted in `model`, with `when` set to words from that agent's prompt and the reply's step number. Only runs you start with a `workflow` step take `answers:`.

- **`step` in a scripted reply is the scenario step's number**, counted from 1 over the whole scenario file, not the reply's place among the replies.
- **Some field names are taken.** A type may not have a field called `id`, `type`, `title`, `state`, `version`, `created_at`, `updated_at`, `archived`, `workspace_id` or `links`; those are the record's own.
- **Every state needs a way out, or `final: true`.** A state no transition leaves is refused unless it says it is an ending.
- **Fixtures persist across scenarios.** The scenarios share one engine: records the first one made are still there in the next, and so is what it sent. Name records so two scenarios do not collide, and count what a later scenario sends from its own start.
- **Days add up over a story.** Every `next_day` moves the same clock on. A story of forty steps can cross a month end, a billing day or a report day you did not plan for; write the date in a comment at each `next_day`.

- **In `with`, money arrives as a number in rupees.** A record or value handed to a step is made plain first: `totals.tcs` is `1234.5`, and `totals.tcs.minor` fails with "needs a value". Write `money(totals.tcs)`.
- **Accepting a client's file is an `owner:` step.** `objects.layout_confirm` and `objects.import_accept` are done only by a person on the screen. In a scenario write `owner: {op: objects.import_accept, expect: {}}` after `objects.import_file`; the check reads the digest the owner would see. In a workflow or a `call` step they are refused.
- **A scenario can change the owner's answers.** `answers:` in a scenario overrides the sample answers for that scenario only, for example `answers: {tax_treatment: igst}`. It changes only the parameters messages are written with, not what is installed: a workflow, routine or permission reads the answers the playbook was installed with. A parameter's `default` wins over its `sample`, so a scenario that needs another value sets it in `answers:`.
- **The check sees a field as filled only when its name is written out**: a value in an `objects.import` mapping, or a key under `fields` in a step's input. A mapping built by an expression is not read, so a generic import is reported as `field_never_filled`. Write one import per kind with its mapping spelled out.
- **`copied_text` shows only after the whole check has run.** Three or more identical long lines in prose (messages, instructions, skills, research, samples, `business.yaml`, `sales.yaml`, the README) copied from another playbook are reported. Write your own sentences from the start rather than adapting another playbook's.
- **`check` and `qualify` take the fixture's own name**, as in `record: inv-1042`, not `$fixture:inv-1042`. The `$fixture:` and `$record:` forms are for the inputs of `call` and `workflow` steps.
- **A rule can read a message's words.** Give the check `applies_to: message` and read `text`:

  ```yaml
  - id: no_service_named
    title: The reminder does not name the treatment
    applies_to: message
    kind: rule
    rule: "empty(fields.service) or not contains(lower(text), lower(fields.service))"
  ```

  A workflow runs it on what it rendered with `playbooks.run_check {check, record, text: "{{ nodes.note.output.body }}"}`, and a scenario with `check: {id: no_service_named, message: reminder, record: appt-1, expect: pass}`.
- **Issuing your own invoice is the owner's act.** A workflow asks first (a person's step, then `money.invoice_issue`, which also waits for the owner's yes), reads the issued invoice, and writes the letter from it: number, date, due date, lines, GST and total. A scenario answers both for the owner, labelled as a test, and the real operation gives the number series and dates. A letter about an invoice that is not issued cannot be written: read `invoice.fields.number` without `?`.

### Learned on the supplier invoice desk (client files in, figures in code, report out)

- **Normal scenarios run first, the others after, all on one clock.** A main workflow run in a later scenario acts on every record earlier scenarios left, such as a month still waiting for files, and `approve: {expect: n}` counts every waiting text. Give each scenario its own businesses, leave nothing waiting that a later run would pick up, and set due dates against the clock the story leaves behind, not the 16 December start. `sent` counts only from the scenario's own start.
- **A fixture that cannot be created says only "could not be created".** The usual cause is a `select` value not in the options (`accountant`, not `accountants`) or a guard on a transition along the way to the fixture's state.
- **`check:` steps take a fixture's name**, and only they (or a workflow's `playbooks.run_check`) count against `untested_check`; a `call` to `playbooks.run_check` in a scenario does not.
- **Templates in workflows lack the message helpers.** `month(...)` or `date(...)` in a human question is refused when the workflow is saved (`unknown_value`). Print the field as stored, or make the words in a code step.
- **A step may not name a node that has not run on its path** (`not_run_yet`), and every condition's `no` must lead somewhere (`hidden_no`), if only to an end.
- **After `owner: objects.import_accept`, move the clock** (`next_hours: {hours: 1}`) before reading what the `objects imported` workflow wrote; it runs on the event.
- **`in` takes 1 to 500 values.** An empty list fails the step; pass a value nothing has (`['none']`) and note when you cut a list at 500.
- **Client files, as the engine reads them today.** `documents.table` and layouts read one header row (a real GSTR-2B has two), a `sheet` refuses a CSV, dates need a four-digit year (Tally's `12-Jun-26` is refused), `objects.import_lines` gives at most 500 lines a call and `objects.query` 1,000 rows, and a layout cannot add several columns into one field. Say these limits in the offer's checks and in the report, and stop a month that is bigger than what one run reads instead of reporting part of it.
- **A code step that throws `new Error('...')` hands its words to the error branch**; a JavaScript mistake comes through only as "The code stopped with an error." Throw your own sentences for every stop you expect.
- **"within 30 days" reads as a promise** to the sample check, even in a description of bills; say "30 days or less from".
- **Recalculate outside the engine from the files themselves.** A short `python3 -I` script that reads the CSV and xlsx as a person would, with row numbers as in the file, and prints the month's fields; feed its output to the scenario's `expect` so the check proves the two equal.
- **outreach.start and a message that is still open.** For the same person, record and purpose, the same words again give back the open message with `existing: true`, but different words while one is still open are refused ("A message to them about this is still open, so this one was not made."). If the workflow means to replace the open one, pass `"if_open": "give_back"` and change it with `outreach.revise`. Otherwise give the start step `on_error: branch` and tell the owner what waits, so a new letter is never lost in silence. The supplier desk stops the month with the reason when a report meets an open chase, and tells the owner when a chase meets an open one.

## A message about something that can change

A reminder is about an appointment, a follow-up about an invoice: things the client can move, cancel or settle without telling your workflow. The finished example is `playbooks/appointment-reminders-and-no-show-reduction` (`reminder-run`, and the story in its `tests/the-story.yaml`).

- **Say what has to stay true, on the step.** `only_while: [{id, field, is, words}]` on an `outreach.start` step: the record, one of its fields (or `state` or `title`), the value it holds as you write the step, and the same in plain words for the person who approves. Code looks again when the owner says yes and at the moment the message leaves. A changed value, or a record gone, archived or merged, keeps the message back and tells the owner why. Write the value the record holds now: a date and time is the number `objects.get` gives (`"{{ item.fields.starts_at }}"`), a stage is its name (`booked`). Every reminder about an appointment carries one for the time and one for the stage.
- **Set the time from the record.** `at: "{{ item.fields.starts_at - 7200000 }}"` is two hours before; give `timing` in words. Quiet hours move it earlier, never later, and a time that has passed by more than half an hour is left out rather than sent late.
- **A moved appointment gets its message written again.** `outreach.start` gives back the sequence already open about the same record and person (`existing: true`) instead of making a second, so on `existing` call `outreach.revise {id, step: "1", ...}` with the new time, text and `only_while`; that takes back the old yes and asks again. Keep the time a message was written for on the record (`reminded_for`), so the hourly run knows which ones to write again.
- **WhatsApp to someone who has not written in a day is a template.** Give `template: {name, language, params}`; the words are the template's, filled in by outreach from what the number holds. If you also render a message file for the same step (for the treatment check and the sample), it has to read exactly as the filled template, and the fixture account's `templates` hold that wording. Tell the client in the proposal that they submit the wording to WhatsApp once.
- **Prove it in the story without telling the workflow.** Approve the reminders, then change the records with `call` steps (`objects.update` a new time, `objects.move` to cancel), move the clock past each old time with `clock_to`, and assert with `sent` and `sandbox.outbox {to, contains}` that `count` is 0 for what must not have gone. A test that takes `only_while` away should make the story fail; `crates/market/tests/appointments.rs` does that.

## A letter about an issued invoice

A letter whose subject names an invoice (`invoice.fields.number`) goes with that invoice's PDF, or the check fails (`invoice_not_attached`). The PDF is the file Money keeps for the issued invoice; nobody writes it by hand.

1. After the invoice is issued, add a `money.document_file` step with `{id: <the invoice>}`. It returns `file_id`, `format` (`pdf`, or `html` on a computer with no browser to print with), `draft` and `missing`.
2. Put a condition after it with three rules that all must hold: `{{ nodes.<step>.output.draft }}` is false, `format` is `pdf`, and `{{ nodes.<step>.output.missing }}` is `empty`. Without the draft test the check fails (`invoice_draft_unchecked`), without the empty test it fails with `invoice_incomplete_unchecked`. On the other branch, a person step tells the owner what is missing (`{{ nodes.<step>.output.missing }}`) and what to do; prepare nothing. Files refuses such a file at the letter too, so this is the second lock, not the only one.
3. On the step that sends the letter, add `files: ["{{ nodes.<that step>.output.file_id }}"]`. Email only. The owner's question shows a File line for it, and a file changed after the yes takes the yes back.
4. Say in the message that the invoice is attached, not that it follows.

### What the owner's bill carries

`playbooks.bill` fills each detail from where the owner gave it, and never invents one. What it cannot fill is named to the owner once, before the first bill (details of the business) or once for the client (details of a client), and that bill is not drafted until it is given. Every detail below is one that rule 46 of the CGST Rules asks an invoice to hold, as read from the CBIC text updated to 13 September 2018 (see `docs/handover/business.md`). **A person must still confirm the legal text, and which detail each sub-rule asks for, against the current rule; until then this list awaits confirmation.**

| Detail | Where it comes from|
|---|---|
| Business address | the workspace's business details (`address`)|
| Business GSTIN | the workspace's business details (`gstin`); not asked when no GST is added|
| Client name and address | the client's customer record (`name`, `address`)|
| Client GSTIN | the client's record (`tax_id`); asked only above ₹50,000 when GST is added|
| Place of supply | the state in the client's GSTIN, else the state on the client's record|
| HSN or SAC code | the playbook parameter named by `billing.yaml` `service_code`|
| Tax and its kind | `tax_treatment` and `tax_rate`; a client in your own state cannot be billed IGST, another state cannot be billed CGST and SGST (said, not billed)|
| Reverse charge | the parameter named by `billing.yaml` `reverse_charge`|

No GST added (`tax_treatment` none) is the normal case of a business that is not registered: then no GSTIN, place of supply, code or reverse-charge answer is asked for or printed.

A playbook with a billing rule declares `service_code` and `reverse_charge` in `billing.yaml` and the two parameters in `playbook.yaml`, as `overdue-payment-follow-up` does.

In the check the stand-in printer makes a small placeholder PDF, and the correspondence shows `Attached: Invoice INV-....pdf (1 KB)` under the letter. The two reference playbooks' `monthly-billing` do exactly this.

A scenario can read and write files, only inside the check's own throwaway folder: `files.get`, `files.read`, `files.write`, `files.list`, `files.mkdir`, `files.versions`, `files.preview` and `documents.make`, `documents.table`, `documents.text`. Nothing that links, brings in or exports a folder of this computer, and no terminals.

## When to stop and ask

Stop, write down what you found and ask the coordinator when:

- **The service needs SMS.** Chausar has no SMS connection, and the check refuses an SMS. Say so in the playbook and offer WhatsApp or email instead; never write SMS steps that cannot run. WhatsApp and Telegram run in the check against stand-ins with their real limits (see "Other channels" in the guide); a WhatsApp message to someone who has not written in 24 hours goes only as an approved template, and the filled template must read exactly as the message you wrote. Never switch a channel to email to get a pass.
- **The service depends on timing finer than a day** ("two hours before"). Rules and messages can read a date and time (`hours_until`, `time`, `datetime`), routines can run every hour, and scenarios move the clock by hours (`next_hours`) or to a time of day (`clock_to`). Outreach steps can wait whole days, working days or hours, or go at an exact time (`at`), which quiet hours only ever move earlier; see "A message about something that can change". Ask when you need more than that.
- **It needs a connector or operation that does not exist.** Look it up in `docs/contracts.md` and the connector catalogue first. Never write a step that pretends.
- **A law matters to what customers read**, and you could read it only in a snippet. Put it under `check_before_relying` and keep it out of messages. If the service cannot be described honestly without it, ask.
- **A price needs a component kind that does not exist** (`fixed`, `recurring`, `per_unit`, `share`).
- **Anything would need a real account, a real send or a real person.**

## Before you say "done"

These come from the second test business, and every author checks them (`docs/reviews/reference-playbook.md`):

1. **A report's totals add up for the person who reads it.** Two figures side by side need the lines that lead from one to the other, with "not explained" as a line of its own.
2. **Every sentence about a figure has a scenario where it would be false.** If a message says "orders still inside the payment wait are not in that figure", a scenario has such an order.
3. **The example customer fits through the limits.** If your sample customer has 640 orders a month, no step may read only 500 rows.
4. **The customer sends what they have.** Nobody rearranges a file into your layout or writes 15 percent as 1500. Read what they send in the form they send it.
5. **A letter that says what was done is filled from the answers of the steps that did it**, never from a count in the template, and a test checks its figures against what the story really did.
6. **A letter about money names the document**: its number, date and due date, taken from the issued record, and how the client gets the document itself.

## What to hand back

- `playbooks/<id>/`, with the check passing. A verdict of `incomplete` is acceptable only for modules that are named as missing.
- The correspondence, read message by message as each recipient would read it. Samples are copied from it, never written by hand.
- A short report:
  - how long it took;
  - which figures are estimates and how the owner will measure them;
  - what is under `check_before_relying`;
  - what the engine lacked, each item with the smallest change that would fix it.
- Commit with explicit paths: `git commit -m "feat(playbooks): <id>" -- playbooks/<id>`.
