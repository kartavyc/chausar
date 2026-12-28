# Playbooks

A playbook is a service business written down as a folder of readable files, complete enough for Chausar to run. It covers who the customer is, how to find and qualify them, what is delivered and how its quality is checked, how money is charged, how results are measured, and the rules and limits that apply. Installing one creates object types, agents, skills, workflows, routines, dashboards and permissions. All of them start paused until the owner activates them.

If you have been handed a research note to turn into a playbook, start with `docs/guides/playbook-author.md`: what to read, the commands, when to stop and what to hand back.

The reference playbook is `playbooks/overdue-payment-follow-up`. Read it next to this guide, and read what its scenarios send in `docs/verification/playbooks/overdue-payment-follow-up/`: every message, in order, with who it went to, from which mailbox, on which day of the story and why.

```
chausar playbook check playbooks/my-playbook          # problems by file and line
chausar playbook check playbooks/my-playbook --json   # the full report
chausar playbook check playbooks/my-playbook --strict # also fail when a module is missing
```

The same check is the operation `playbooks.check {path}` or `{files}`.

## Writing one, in order

Write the files in this order. Each one leans on the ones before it, and the check finds mistakes sooner this way.

1. **The research note.** Start from `docs/research/businesses/<id>.md` (see "Working from a research note" below). Do not start writing files before you can say who pays, for what, and why now.
2. **`business.yaml`.** The customer, the problem, the offer, the prices as parameters, the economics and the limits. Every offer line names what delivers it (`by`), so leave those for now and come back.
3. **`objects.yaml`.** The records the work needs, their fields and their stages. A stage change the system makes needs a step that makes it.
4. **`playbook.yaml`.** The questions the owner answers (prices, mailboxes, days), the permissions and the sources.
5. **`messages/*.md`.** Every message, written as the person who reads it would want it. Read each one aloud as a busy recipient and as one who has already done what you ask.
6. **`team.yaml` and `instructions/`.** As few agents as the work needs. An agent reads and drafts; code decides.
7. **`workflows/*.json`.** The work itself: queries, checks, moves, renders, outreach and the owner's choices. Agent steps declare the shape of their answer.
8. **`delivery.yaml`, `sales.yaml`, `billing.yaml`, `measure.yaml`, `routines.yaml`, `connectors.yaml`.** Now that the workflows exist, each step, stage, invoice and metric can name what does it.
9. **`fixtures/` and `tests/`.** Invented records, then the scenarios: the whole story once (a `normal` scenario), then what goes wrong.
10. **`samples/`.** Copy a finished message from the scenario's correspondence, so the sample is what the playbook really sends.
11. **Check, read the correspondence, fix, repeat.** A playbook is finished when the check passes and a person reading every message it sent would be content to have sent it.

## What makes a service worth buying

The check can tell you a playbook is consistent. It cannot tell you anyone would pay for it. Before writing, be able to answer these from the research, with sources:

- **Someone already pays for this, or loses money without it.** Name what they use today and what it costs them (`problem.cost`, `problem.alternatives`). "Nice to have" is not a business.
- **The outcome is countable.** The owner and the client can see it each week: money collected, hours saved, listings live. That is what `outcome.measured_by` and the metrics show.
- **Most of the work can be done by Chausar, and the rest is clear.** Queries, rules, messages, reminders and reports run in code. A person approves what leaves and makes the decisions that need judgement. If most of the value is in a person's skill, write that down: the playbook prepares and the person decides.
- **The price follows the value.** A monthly fee for the steady work, and a share or a per-unit price where the result varies, worked out from records the client can check. Never a price the owner did not set.
- **It is lawful and kind.** The limits are known and sourced. Messages are polite, true and easy to stop. Customers who should be turned away are named in `not_for` and `disqualify`.
- **The first customers can be found.** There is a routine that finds them (`no_prospecting`), through a channel that allows it, with a first message written honestly for how the person was found.

## Working from a research note

The notes in `docs/research/businesses/` follow `method.md`, and `index.json` lists them with a one-line customer, problem, outcome and the connectors each one needs. A note's numbered sections map onto the files:

| Research note section | Goes into |
|---|---|
| 1 Customer and the moment they buy | `business.yaml` customer; `sales.yaml` qualification |
| 2 The problem in their words | `business.yaml` problem, with `sources` in `playbook.yaml` |
| 3 Competitors and what they charge | `business.yaml` alternatives and pricing guidance, in words; the figures go in the source's `supports` (`states_price` refuses prices in text) |
| 4 Outcome and proof of delivery | `business.yaml` outcome; `measure.yaml` metrics; `delivery.yaml` evidence |
| 5 First ten customers | `sales.yaml` channels; a prospecting workflow and routine |
| 6 Qualification questions and reasons to say no | `sales.yaml` qualification and `disqualify`; `business.yaml` `not_for` |
| 7 What must be collected | `sales.yaml` onboarding form; object fields |
| 8 Production process | `delivery.yaml` steps; workflows |
| 9 Quality checks | `delivery.yaml` checks (rules for A, judges for B) |
| 10 Unit economics | `business.yaml` economics, with `estimate` where nothing is measured |
| 11 Exceptions and complaints | `delivery.yaml` exceptions; workflow branches to the owner |
| 12 Retention and next sale | `sales.yaml` retention and upsell |
| 13 Rules, platform limits, risks | `business.yaml` limits, each with a source and the check that enforces it |
| 14 Open-source projects and APIs | `connectors.yaml`, each with a manual path |
| 15 Three test scenarios | `tests/`, with the reference's `normal` scenario as the model |

Copy nothing from the note into customer text that the note marks uncertain. A legal point read only in a summary or search snippet goes in `business.yaml` under `check_before_relying`, with what could not be confirmed and why, and never into a message. The owner sees that list before installing.

If you are a model writing a playbook from a note, work file by file in the order above, run the check after each group of files, and fix errors in the order they are listed. Do not invent a figure, a law, a price or a person. When the note does not say, write `estimate` with how the owner will measure it, or leave the limit out and say why in the note.

## How the validator works

The validator does not trust the text. For each check it:

1. Loads every file strictly. Unknown fields, wrong kinds and bad YAML are errors, reported with the file and line.
2. Starts a throwaway engine on its own empty home, with no keys. It holds only the business, workflows, outreach, dashboards, agents, sites, job search and market modules. There is no terminal, browser, computer, web, content, provider or connector module in it. What those modules' operations do is judged from the contract list in `crates/market/src/check/tools.rs`, which a test holds to the full engine, so a playbook that uses `browser.read` is checked, not blocked. Mailboxes are stand-ins: outreach sends to them exactly as to a real inbox, and nothing leaves the process. AI answers come only from the scenario's `model` replies; a question none of them matches fails. A test step, workflow step or routine that would run anything outside these areas (`check_refused`) stops every scenario from running. Checking never runs what it checks. Connectors and their tools are looked up in the real connector catalogue (`unknown_connector`, `unknown_connector_tool`). The engine's clock starts at 10:00 UTC on 16 December 2026 and only moves when a scenario says so.
3. Checks what only the playbook knows: that every tool, agent, skill, message, check, metric, state and field it names exists, that nothing approves on a person's behalf, that every check's result is read, that replies are routed by kind before meaning, and that every field a rule reads is filled by something.
4. **Installs the playbook into that engine with the sample answers**, through the owners' own operations: `objects.type_save`, `skills.save`, `agents.create`, `workflows.save`, `routines.save`, `dashboards.save` and `permissions.save`. Whatever they refuse, or say is still wrong with a draft, is reported against the file and line it came from. The validator keeps no copy of other modules' rules. When a module is missing, everything it would have judged is **blocked**, not passed: the items it would make, the workflows that use it, and the entry in `requires.modules`. An item that was not made because something before it was not (an agent that needs a refused skill, say) is `waiting_on`, and names that first cause: fix it and the rest follows. A workflow waiting on an agent is still judged by `workflows.validate`, assuming the agent will exist. Every metric is run for real.
5. Runs the test scenarios, as described under "Test scenarios" below. Workflow steps run the installed workflow on real records made from the fixtures.
6. Compares long lines with every other playbook in the same folder to catch copied text.

There are three verdicts:

- **pass**: no errors and nothing blocked.
- **incomplete**: no errors, but some checks could not run because a module is missing. `--strict` turns this into a failure.
- **fail**: at least one error.

Warnings are worth fixing, but they do not fail a playbook.

## The folder

| File | Required | What it holds |
|---|---|---|
| `playbook.yaml` | yes | id, version, title, compatibility, parameters, permissions, sources, changes |
| `business.yaml` | yes | customer, problem, outcome, offer, pricing, economics, limits |
| `sales.yaml` | yes | channels, research, qualification, process, onboarding, retention, upsell |
| `objects.yaml` | yes | object types with fields and states |
| `team.yaml` | yes | agents |
| `connectors.yaml` | yes | outside services, each with a manual path |
| `routines.yaml` | no | scheduled checks and actions |
| `delivery.yaml` | yes | production steps, quality checks, evidence, exceptions, first delivery |
| `billing.yaml` | yes | invoices, terms, late payment, disputes, tax |
| `measure.yaml` | yes | metrics, dashboards, the improvement loop |
| `workflows/*.json` | at least one | workflow definitions |
| `messages/*.md` | at least four | message templates with front matter |
| `instructions/*.md` | one per agent | each agent's standing instructions |
| `skills/<name>/SKILL.md` | optional | skills in the SKILL.md format |
| `tests/*.yaml` | at least three | test scenarios |
| `fixtures/*.yaml` | as needed | invented records the scenarios use |
| `samples/*.md` | at least one | a finished deliverable, at full length, with invented data |
| `README.md` | optional | a short note for people browsing the folder |

Files are text, at most 256 KB each and 8 MB in total. Symbolic links and dotfiles are ignored. Any other file is an error.

## playbook.yaml

```yaml
format: 1
id: overdue-payment-follow-up        # lower case, digits, hyphens
version: 1.0.0                       # semver; bump it for every published change
title: Overdue invoice follow-up desk
summary: One or two sentences.
category: professional-services
publisher: {name: Chausar, id: chausar}
licence: CC-BY-4.0
languages: [en]
requires:
  engine: ">=0.1"                    # semver range the engine must satisfy
  modules: [business, agents, workflows, outreach]
parameters: [...]
permissions: [...]
sources: [...]
changes: ["1.0.0: first release."]
icon: receipt                        # optional simple line icon; the category's otherwise
currency: INR                        # how money is shown in messages
```

### Parameters

Parameters are the questions asked at install. The answers are available everywhere as `params.<id>`.

```yaml
- id: monthly_fee
  question: What do you charge a client each month to run their follow-up?
  help: Optional guidance shown under the question.
  kind: money        # text long_text number integer money percent boolean select email url hours
  required: true     # default
  sample: "4000"     # used by the validator and the scenarios, never at install
  shareable: false   # may this answer travel in an export? money and percent default to false
```

**Prices belong to the owner.** A `money` or `percent` parameter may not have a `default`; doing so is the error `priced_default`. Write the price in `sample` so the validator can work out the economics, and use `{{ params.monthly_fee }}` in messages. The validator also refuses any price written as text in customer-facing files (`states_price`).

### Permissions

Each permission becomes a policy, created disabled until activation.

```yaml
- id: start-sequences
  title: The reminder writer may prepare reminder sequences
  why: Explain to the owner why this is needed.
  rule: allow                        # allow | ask | deny
  tools: [outreach.start, outreach.revise, outreach.pause, outreach.stop]
  agents: [reminder-writer]
  count_per_day: 60
```

What a playbook may grant is judged in code, from what each tool really does, never from the permission's title. "Really does" means the call as written: the checker asks the engine for the facts of each workflow step's call with its real input (`Ctx::facts`), so `outreach.start` to an outside address counts as sending, and a call that reaches a price counts as spending, even where the operation's least effect is smaller. A call whose input is only known when it runs is judged when it runs, the same way. Installing and updating refuse a playbook that breaks any of these rules, and the checker reports each as `grant_refused`, in the same words:

- An `allow` names its tools and its agents. Kinds of action on their own (`effects`) are not enough, and neither is "every agent".
- **Name every agent with a hand in the work.** A call runs with the least authority among everyone who wrote, changed or started it. When a workflow's agent step leads to a tool call, or an agent starts the workflow, each of those agents must be in the `allow`, or the call is asked or refused when it runs. The reference names `desk-lead` on its one `allow`, because the desk lead reads the pages the search finds.
- No `allow` for a tool that deletes, changes permissions or connections, or runs code on this computer. A tool whose effect cannot be worked out counts as the most serious thing it could be.
- An `allow` that reaches outside the business (send, publish, spend) needs `count_per_day`. One that spends also needs `max_each`, `max_per_day` or `max_per_month`, each naming a money question the owner answers, with no default.
- No agent is installed `autonomous`.
- A routine's `check` may only read. A routine that runs an operation by itself may not send, spend, delete or change permissions.

The preview shows each permission in words: who it covers ("every agent" when it names none), what each tool does, and its limits ("no limit" when it has none). It also shows each agent's autonomy and each routine's schedule and check. An update's dry run lists what it changes in these.

The owner's yes is held to what was shown. The preview returns a `fingerprint` of the files and answers, and `playbooks.install` takes it back. If anything changed in between, including a file in a folder source, installing refuses and asks for a new preview. Updates work the same way, through the dry run's `fingerprint`. A playbook's permissions are saved with the origin `playbook:<id>`, never as the owner's own rules.

Approving is a person's act. A permission, an agent's tools or a workflow step that holds an approve operation, such as `outreach.approve`, is the error `approve_by_machine`. Sending hours and daily limits belong in outreach's own limits, not in a permission.

### Sources

Every factual claim about law, prices, platforms or the market needs a source. At least three are required.

```yaml
- id: tally-msme
  title: MSME payment rules
  publisher: Tally Solutions
  url: https://...
  review_by: "2027-06-30"   # after this date the validator warns the source is stale
  supports: The claim this source backs, in one sentence.
```

## business.yaml

- **customer**: `who`, `size`, `where`, `buyer`, the `signals` that show they need it now, and `not_for` (who to turn away).
- **problem**: `statement`, `cost`, and the `alternatives` they use today.
- **outcome**: `statement`, plus `measured_by`, which names metric ids from `measure.yaml`.
- **offer**: `name`, `summary`, `deliverables`, `includes`, `excludes`, `cycle` and `pilot`.
- **pricing**: `model`, a list of `components` (`kind: fixed | recurring | per_unit | share`, with `price` naming a money or percent parameter), and `guidance`.
  - A monthly `recurring` component must say how the month a client starts and the month they leave are charged: `part_month: <parameter>`, where the parameter is a `select` with exactly the options `full` and `by_days`. With `by_days` the fee is the share of the month's days the client was in the billed state ("14 of 31 days (18 December to 31 December)"). Say the answer in the proposal in plain words (`{{#if params.part_months == 'by_days'}}`). The check calls a missing one `part_month`.
- **economics**:
  - `assumptions`: each has an `id`, `value`, `unit` and `source`. The source is a source id, or `estimate` with a note on how to replace it.
  - `formulas`: expressions over `a.<assumption>`, `params.<parameter>` and `f.<formula>`.
  - `sensitivity`: which numbers matter most.
- **check_before_relying**: what you could not confirm from an official text, and why. Shown to the owner before installing, kept out of anything a customer reads.
- **limits**: each limit has a `kind` (law, tax, platform, privacy, ethics or professional), the `rule`, how it is `handled`, its `sources` and the checks that enforce it (`enforced_by`).

## objects.yaml

Each type has `name`, `title`, `plural`, `icon`, `description`, `title_field` and a list of `fields`. Use your own names, with a short prefix such as `od_`, so they do not collide with built-in types.

A field has these keys:

- `name` and `title`.
- `kind`, which is one of text, long_text, number, integer, money, boolean, date, datetime, select, multi_select, email, phone, url, file, json, relation or computed.
- Optional: `required`, `options`, `to` (the target of a relation), `help` and `sensitive`.
- `expr`, the expression for a computed field.

Fields marked `sensitive` are never exported.

`states` holds the type's state machine:

- `states`: a list of states, each with `name`, `explain` and `final`.
- `transitions`: a list of `{from, event, to, guard?, by}`.

The validator audits the machine: every state must be reachable, every non-final state must have a way out, and guards must evaluate.

## sales.yaml

- **channels**: where customers are found. Each channel has its `steps`, `limits` (how much, how often) and the `messages` it uses.
- **research**: what to look up about a prospect, from which `source`, and which field it `fills`. Its `rule` keeps the research honest.
- **qualification**:
  - `rules`: points awarded `when` an expression holds.
  - `disqualify`: rules that end the conversation, with a reason.
  - `tiers`: each has a minimum score and an action.
- **process**: one stage per sales state (`type.state`), each with an owner, messages, a wait in days and an exit.
- **onboarding**: the intake form (fields with `valid` expressions and the text to show when missing), plus what is `required` before work starts and what happens `until` it arrives.
- **retention** and **upsell** plays.

## team.yaml and instructions

Each agent has an `id`, `name`, `role`, `responsibilities`, `never` (what it must not do), `instructions` (a path under `instructions/`), `tools`, `skills` and `autonomy`.

`autonomy` is `suggest` or `prepare`. Agents never run fully on their own from a playbook.

Instructions must be at least 600 characters. They should cover what the agent does step by step, what it refuses, and when it stops and asks the owner.

## Contacting people: use outreach

If any message's audience is a `prospect` or a `client_customer`, the playbook must contact them through `outreach.*`. Outreach checks consent and do-not-contact lists, sending hours and daily limits, and approval of each text.

- Using `inbox.send` in an agent's tools or a workflow is the error `send_without_outreach`.
- A playbook that writes to such people with no `outreach.*` at all is also an error.
- A workflow step whose operation leaves the business must come after a `human` step on every path (`ungated_send`). `outreach.start` does not send: it prepares a sequence that waits in outreach for a person to approve each exact text. Prefer it to a human step, so nothing is approved twice.
- **Whose mailbox.** `from` is exactly one of `{connection_id}` or `{whose: {type, id}}`.
  - Notes to the owner's own prospects and clients leave from one of the owner's own mailboxes, usually named by a `connection` parameter: `"from": {"connection_id": "{{ settings.params.desk_mailbox }}"}`.
  - A message to a client's customers (audience `client_customer`) leaves only from the client's own mailbox: `"from": {"whose": {"type": "od_client", "id": "{{ item.fields.client }}"}}`. Outreach picks the mailbox in code, from the one the owner marked as belonging to that client (`connections.belongs`, which only a person can set). The record the message is `about` must be that client, or point to it with a relation field. Asking for another client's mailbox, by `whose` or by id, is refused (`sender_client`), and nothing falls back to the owner's address.
  - So do not keep a mailbox in a client's fields. Make connecting it a delivery step for the owner ("Connect the client's mailbox and mark it as theirs"), and check it before the client starts: `outreach.preflight` with the same `from` returns the blocks, and a `sender_client` block means there is none yet. The reference's `start-client` workflow does exactly this.
  - The checker refuses a message to a client's customers sent from an account of the business's own (`customers_from_own_account`), and a `whose` type that is not one of the playbook's types (`unknown_whose`).
- For relationship messages such as payment reminders, pass `basis` (the record behind it).

**Replies.** Start a reply workflow on the outreach event `heard`, which fires once for every answer, stops, bounces and automatic replies included. `replied` fires only for an ordinary answer, so a workflow on it never sees the rest. Pass `message_id` from the event to `outreach.classify_reply` with your `intents`. It returns `kind`, decided in code (`bounce`, `auto`, `complaint`, `stop`, `reply`), and for real replies an `intent` from the playbook's own list (`intents: [{id, means}]`), or none when it could not be read. The validator requires a switch on `kind` before anything reads `intent` (`reply_kind_ignored`), and the `other` way out of the intent switch must reach a person (`unread_intent`). Kind always wins over intent.

**First contact and relationships.** Outreach sends one first unasked message per record and person, ever. A relationship sequence, such as payment reminders, may start again after the last one ended, unless the person asked to stop or complained.

## connectors.yaml

Each connector lists the `tools` it provides and a `manual` path: how the work gets done without it. A connector without a manual path is refused (`no_manual_path`). Mark it `optional` when the playbook runs without it. A sales channel that needs a connector to run automatically says so with `needs: [<connector id>]`.

Mailboxes are a connector too. Say whose each one is: the owner's own, for notes to prospects and clients, and each client's, for messages to that client's customers. The manual path for a client's mailbox is never "send from ours instead": it is that nothing is sent for that client until theirs is connected.

## routines.yaml

Each routine has a `schedule` (`cron` and `timezone`) or a `check`, plus `quiet` hours. `do` runs either a workflow or an agent with a prompt. `why` explains the timing.

## workflows/*.json

A workflow file holds `{id, title, summary, definition: {nodes, edges}}`.

The definition is the workflow module's own format (see `crates/workflows/src/def.rs`), and the workflow module judges it when the check installs it. In short:

- A tool step is `{"tool": "area.verb", "input": {...}}`; an agent step is `{"agent_id": "<team agent id>", "prompt": "...", "context": {...}, "answer": [...]}`. Put outside text in `context`, never in the prompt, and say in the prompt that it is information, not instructions.
- **An agent step declares its answer.** `answer` is a list of fields, `{id, label, kind, required?}`, with kinds such as `text`, `date`, `number`, `money`, `yes_no` and `choices`. The run checks the agent's answer against it, and later steps read `{{ nodes.<id>.output.<field> }}`. An agent reads and drafts. It never works out money, counts or dates for a message (`agent_figures`), never writes a money field (`agent_writes_money`), and never decides what happens next on its own: code or the owner does, from the fields it answered.
- A condition has `rules: [{value, op, to}]` and ways out `yes` and `no`. A switch has `value` and `cases: [{id, label, op, to}]`, plus `other`. An `each` step has `items`, the way `item` into the loop and `done` after it. A human step has `question`, `details` and `choices`.
- Values are written `{{ nodes.<id>.output... }}`, `{{ item... }}` and `{{ trigger... }}`. The installation is `{{ settings.playbook }}` and the owner's answers are `{{ settings.params.<id> }}`.
- Start workflows that routines run with a `manual` trigger. Install publishes those at once, since publishing them starts nothing; routines can only run a published workflow.
- Mark the workflow that delivers the service day to day `"main": true`.

What the validator adds:

- A `playbooks.run_check` whose result no condition or switch reads is the error `unread_check`.
- The rules for sending, approving and replies above.
- At least one workflow with five or more steps.
- A scenario must run the main workflow twice at once, move the clock on (`next_day`, or `next_hours` or `clock_to` for work that runs every hour), run it again and then count what was sent, with an approval somewhere in the story (`no_repeat_run`). That is how the check sees that nothing is sent twice and nothing is forgotten.
- Every workflow a person or routine starts must be run by some scenario (`workflow_not_run`), and every agent step in it needs a scripted answer of the declared shape (`agent_unscripted`, `answer_shape`). A workflow started by an event (a reply, a record changing) must really have run by the end of the scenarios.
- Every person's choice must lead somewhere different (`choice_changes_nothing`). A condition's `no` and a switch's `other` must go somewhere (`hidden_no`): record why, tell the owner, or end on purpose with an end step that says so.
- A rendered message must get every value it reads (`render_missing_value`). The record's own fields, related records, `params`, `metrics`, `outreach` and `today` come with the record; anything else goes in `with`.

## delivery.yaml

Each step needs an `owner` (an agent id, `owner` or `client`) and the following:

- `how`: how to do the step by hand.
- `if_fails`: who is told and what they do when the step cannot be done or its checks fail.
- Optional: the `workflow` node it maps to (`workflow-id#node-id`), the `checks` it must pass, and whether it needs `approval`.

A step with no owner is the error `no_owner`; one with no `if_fails` is `no_failure_path`.

Something only the owner can do (disconnect a mailbox, sign a document) is a `human` step in the workflow that asks for it, plus an exception that keeps it on the owner's list until it is done. An exception's `detect` is checked by the daily clock; a record's `mailboxes` (the connections marked as belonging to it) is readable there, so `if: "len(mailboxes) > 0"` on an ended client raises it until the mailbox is gone.

**Checks** come in two kinds:

- `kind: rule` checks are expressions the validator runs.
- `kind: judge` checks have a rubric of at least two points, for a model or a person to apply.

At least three checks are required, and at least two of them must be rules. Message checks see the rendered message as `text`.

The file also holds:

- **evidence**: what is kept to prove the work was done.
- **exceptions**: at least four, each with who handles it and when to raise it with the owner.
- **first_delivery**: the owner's checklist for the first run after install.

## billing.yaml and measure.yaml

**Billing** lists:

- the invoices, built from pricing components. Each says `every: month` or `once`, `for: {type, if, bill_to}` and, for a share or per-unit price, the `quantity` metric worked out per client for the month. `bill_to` names the relation field that points at the customer, organisation, person or lead billed (`bill_to`). `due_days`, `tax_treatment` and `tax_rate` name the owner's answers.
- payment terms
- what happens when payment is late
- how disputes about the owner's fee are handled
- a note on tax

**Measure** lists:

- At least four metrics. Each is an `objects.query` with `measures`, or an `expr` over other metrics (`m.collected / m.billed * 100`), plus a `unit` (`percent`, `count`, `days`, or a currency code such as `INR`) and whether up or down is good. A query may put its groups into `bands`, for example days overdue: `{by: "days_since(key.due_on)", edges: [30, 60, 90], labels: [...]}`. Computed fields cannot be summed or grouped, so store what you need to add up.
- A `target` names a parameter whose kind matches the unit: a percent for `percent`, money for a currency (`target_kind`).
- Dashboards with pages and widgets.
- The improvement loop: what is read, at what cadence, and what an agent may change on its own.

## messages/*.md

```markdown
---
id: reminder-friendly
title: Reminder 1, friendly
channel: email            # email whatsapp sms letter in_app document
audience: client_customer # prospect client client_customer owner
purpose: A gentle first note a few days after an invoice falls due.
subject: "Invoice {{ fields.number }} from {{ client.business_name }}"
approval: always          # always | first_per_recipient | never (never only for the owner)
variables: [fields, params, client]
---
Hello {{ fields.debtor_contact? }},
...
```

Every value a template uses must have its root listed in `variables`. `params.*` must name a real parameter.

**Reports "since the last one".** A message that reports what happened for a record (a weekly report, a monthly statement) renders with `since_last_report: true` on its `playbooks.render` step, never a fixed number of days. A fixed window loses what was recorded later on report day, what was recorded late, and everything in a week the report did not run. With the flag:

- every metric with a `period` counts what was **recorded** after the last report of this message for this record was prepared and up to now, whatever date the item itself carries;
- `listed.<metric>` gives the rows that metric counts, each with its relation fields under the relation's name (`item.invoice.number`), so the message can list each item with its own date;
- `report.first`, `report.last_on`, `report.from` and `report.to` name the days covered. Say them in the message.

The mark moves only when the rendered text is really prepared by outreach for that record, so a preview or a report that was refused moves nothing, and the same report run twice is not counted twice. Reading `report.*` without the flag is an error.

**Say only what was done.** A message that says something was removed, deleted or erased is sent only by a workflow with a step that removes it (the check calls it `unbacked_removal`). The check sees that a removal happens, not that it covers everything the words claim: list exactly what was removed, what is kept, why and for how long. `privacy.forget` works across the whole workspace and is not for one client's records. To empty fields on one client's records for good, use `objects.erase_fields {ids, fields}` (the owner, or an approved run; the approval shows the records and fields). It empties them on the records, in their change history, in search and in the approvals, receipts, suggestions and cached dashboards that quoted them, and answers per record and field what it emptied and what it kept, so the letter can be filled from that answer. It does not reach messages (what outreach sent, the replies it read) or files, and a field the type requires cannot be emptied, so a letter may not say those are gone. Emptying fields with `objects.update` leaves the old values in the history. A reason for keeping something that rests on a law you could not read in an official text goes in `check_before_relying`, and the message states the owner's own answer instead (`params.accounts_kept_years`).

Write each first message honestly for how the person was found. Someone who was referred, someone who asked and someone you know are three different openings; never thank a stranger for asking.

A prospect email must say how to stop hearing from you ("reply stop" or an unsubscribe line). Customer-facing text may not contain prices, promises of results, or anything that looks like a secret.

## Expressions

Expressions are used in guards, rules, checks, formulas, form validation and computed fields.

- **Values**: numbers (exact decimals, never floats), `'text'` or `"text"`, `true`, `false`, `null`, and lists `[a, b]`.
- **Paths**: `fields.amount`, `params.monthly_fee`, `a.invoice_value`, `f.overdue_value`, `text`, `value`.
- **Operators**: `and`, `or` and `not`; `==`, `!=`, `<`, `<=`, `>` and `>=`; `+`, `-`, `*` and `/`; brackets.
- **Functions**:
  - `len(x)` and `empty(x)`
  - `contains(text, part)` and `any_of(text, [parts])`
  - `lower(x)`
  - `min(a, b)`, `max(a, b)` and `round(x, places)`
  - `coalesce(a, b, ...)`
  - `in(x, [list])`
  - `sum(list)` and `count(list)`
  - `today`, `days_since(date)` and `days_until(date)`, counted in whole days
  - `now`, `hours_until(moment)`, `time(moment)` ("10:30") and `datetime(moment)` ("17 December 2026 at 10:30") for a date and time (a `datetime` field), read in the business's time zone
  - `money(x)` or `money(x, 'USD')`, and `date(d)`, for writing values out

A missing value is `null`. Use `coalesce` when a field may be empty.

A rule about a record sees `fields`, `params`, `state`, `today`, each related record (fields and `state`) under its relation's name, and `outreach`: what outreach has sent about the record, as `outreach.sent`, `outreach.last_sent_on`, `outreach.waiting`, `outreach.replied` and `outreach.stopped`. A field a rule reads that nothing in the playbook fills (research `fills`, the onboarding form, a delivery step's `produces` as `type.field`, a workflow that writes it, or a formula) is the error `unfilled_field`.

Money stored by the engine as `{minor, currency}` reaches expressions and templates as a decimal in major units.

## Templates

- `{{ path }}` inserts a value. Rendering refuses when the value is missing, so a reminder is never sent with a blank amount.
- `{{ path? }}` is optional and inserts nothing when the value is missing.
- `{{#if expr}} ... {{else}} ... {{/if}}` and `{{#each list}} {{ item.x }} {{/each}}` are supported.
- **Limits**, so no package can crash or stall the engine: an expression has at most 32 levels, 150 operators and 5,000 words; a template at most 8 blocks inside one another, 20,000 rounds of all its loops together and 2 MB of text; a metric worked out from others (`expr`) may use only metrics that count records; a `next_day` or `next_hours` step moves at most 3,660 days; YAML aliases that multiply and nesting deeper than the parser allows are refused when the files load.
- Values are written by their field's kind: money with its currency and grouping (₹48,000, ₹1,88,000 in rupees), and dates in words (19 November 2026). Use `money(x)` and `date(d)` for values that are not fields, such as answers or figures passed in `with`.

When a template renders for a record, its context holds:

- `fields`, `state`, `params`, `today` and `outreach`
- each related record under its relation field name: for example, `client.business_name` for an invoice whose `client` field points at a client
- whatever the caller passes in `with`

## Test scenarios

```yaml
id: printer-month
title: What the scenario proves
kind: normal            # normal missing_information duplicate timeout unauthorised_change pushy_client edge
today: "2026-12-16"     # the day rules count from; this is the default
fixtures: [fixtures/printer.yaml]
answers: {monthly_fee: "4000"}   # otherwise each parameter's sample
steps:
  - economics: {expect: {margin_per_client: 7250}}
  - qualify: {record: printer, expect: {tier: strong, points: 9}}
  - check: {id: reminder_allowed, record: inv-1042, expect: pass}
  - check: {id: no_threats, message: reminder-review, record: inv-1066, expect: pass}
  - render: {message: reminder-formal, record: inv-1051, expect: {contains: [MSMED Act], absent: [interest]}}
  - render: {message: weekly-report, record: client-missing, expect: {refused: report}}
  - transition: {record: inv-1051, event: promise, expect: refused}
  - form: {answers: {email: nope}, expect: {missing: [contact_name], invalid: [email]}}
  - call: {op: objects.move, input: {id: "$fixture:inv-1042", event: dispute}, expect: {}}
  - workflow: {id: reminder-run, expect: {}}
  - approve: {expect: 1}     # the owner approves every text due today; it then leaves, or one set for
                             # an exact time (`at`) waits for the clock to reach it
  - sent: {expect: 1}        # messages that left since the scenario began
  - next_day: {days: 1}
  - reply: {from: payables@konkanfoods.example, text: "Please stop emailing us.", expect: stop}
```

Two more steps act for the owner, and say so in the report:

```yaml
  - workflow:
      id: start-client
      input: {client_id: "$record:od_client:Meera Textiles"}
      choices: {connect: noted}          # the owner's choice at a human step, by step id
      answers: {}                        # agent steps' answers, by step id, in the declared shape
      expect: {}
  - answer: {workflow: client-replies, step: send_q, choice: send}   # a run something else started
  - call: {op: sandbox.connect, input: {ids: [con_meera]}, expect: {}}
  - call: {op: sandbox.belongs, input: {id: con_meera, to: {type: od_client, id: "$record:od_client:Meera Textiles"}}, expect: {}}
```

`$fixture:<ref>` names a fixture record, `$record:<type>:<title>` a record the story made on the way, and `$installation` the installation. `sandbox.connect` connects stand-in mailboxes, and `sandbox.belongs` marks one as a client's, in place of the owner's own act in `connections.belongs`. `sandbox.disconnect {id}` removes one, in place of the owner disconnecting it. The correspondence labels each as a test, not the owner's act.

**Other channels.** A `con_` id in a fixture record is a stand-in mailbox. For WhatsApp or Telegram, list the account in a fixture file's `accounts:` with its `channel` and, for WhatsApp, the `templates` Meta approved for the number (`{name, language, text}`, values as `{{1}}`, `{{2}}`). The stand-ins refuse what the real service refuses: on WhatsApp, free text only within 24 hours of the person's last message and otherwise only an approved template with exactly its values (none empty, no line breaks), at most 4,096 characters of text and 1,024 for a filled template, numbers with their country code. A step with a template has no words of its own: outreach fills in the template the account holds and that is the text the owner approves. Words passed beside it must read exactly the same, or the step is refused, so a message file rendered for the same step has to match the template word for word; that is how the check proves the template says what the playbook means. A Telegram bot writes only to someone who wrote to it first. Chausar has no SMS connection, so an SMS is refused. `sandbox.receive {from, text, to: <account>}` has someone write first, as opening a chat does. The correspondence names the channel and the template of each message that is not mail. `sandbox.find_anywhere {text}` lists every table and column of the store that still holds the words, to prove a removal. **What only a person does on the screen.** Confirming how a client's file is read and accepting or declining what it becomes are the owner's alone (`objects.layout_confirm`, `objects.import_accept`, `objects.import_decline`): a workflow, a routine or a `call` step that names one is refused by name. A scenario does them with `owner: {op, input, expect}`. Leave out `id` to take the newest one waiting, and never give `seen` or `hash`: the check opens what the owner would be shown and passes its digest, so what is accepted is what was shown. The job search's own decisions are done the same way: whom to help from the waiting list (`careers.lead_pick`), a term such as the price (`careers.terms_set`) and a worry that was looked at (`careers.flag_decide`). In that module only what reads an employer's site or another service's records is missing from a check, so a scenario adds its jobs with `careers.role_add`. This exists only in the check, and the correspondence says it was the owner in this check. A scenario's files live in the check's own throwaway folder: `files.write`, `files.read`, `files.get`, `files.list` and `documents.table` work there, and nothing outside it can be read. Money's invoice PDFs are printed there by a stand-in printer as small placeholder PDFs. `sandbox.outbox {to, contains}` lists what left, to that address or holding those words, with a `count`, so `expect: {output: {count: 0}}` proves something never went.

A `reply` step has someone answer the last message sent to them. Set `reply_to_subject` to the unique subject of an earlier sent email to answer that one. Set `unverified: true` to simulate a sender whose address the mailbox did not verify. The step waits until outreach has heard it and the workflows listening have finished, and compares the kind outreach decided.

**Model answers.** A scenario's `model` list scripts every question a model is asked. Each reply has `when` (words the prompt must contain), optionally `step` (only at that step of the scenario, counted from 1, for the same question asked twice with different answers), and `text` or `data`. Outreach's own reading of a reply and the workflow's `classify` are questions too, so every reply is scripted twice: outreach's reading with `when: "- not_now:"` and `data: {intent, summary, asks_to_stop}`, where `intent` is one of outreach's own (`interested`, `not_now`, `not_interested`, `wrong_person`, `question`, `other`), and your `classify` with `when: Say what they mean` and an intent from your list. Agent steps in a run that a reply started are scripted here too, with words from the agent's prompt; only a `workflow` step takes `answers:`. An answer that must name something by an id made on the way, such as the sentence of a profile a line of a CV rests on, says `$named:<words>`: the id in square brackets in front of those words in the question. A scripted answer that does not fit its format is reported with the reason. In a flow mapping, quote text that holds a comma. A question no reply matches fails at once, naming the step and the question.

```yaml
model:
  - {when: "Say what they mean", step: 14, data: {intent: promise, summary: Promises to pay on 28 December.}}
```

Nothing in a scenario is the owner's yes. Every approval, choice and answer is labelled in the report as the scenario's, a test in place of the owner.

**The correspondence.** Every message that leaves a stand-in mailbox is kept, in order, in the report's `scenarios[].transcript` (`--json`): its number, the story's day and time, to, from (with whose mailbox it is), subject, words, purpose, the record it is about, the step that prepared it and the step that released it, and the name and size of every file that went with it. As in the real inbox, a file that is missing, or is not the one agreed to, stops the message. Read it all before calling a playbook done. The reference keeps its correspondence in `docs/verification/playbooks/overdue-payment-follow-up/`, and `crates/market/tests/reference.rs` fails when a word changes, until it is written again with `CHAUSAR_BLESS=1` and read.

A fixture record may carry `outreach: {sent, last_sent_on, waiting, replied, stopped}` for rules that read what was sent.

The rules for scenarios:

- A normal, a missing-information and a duplicate scenario are required.
- Every step must assert something. A step that cannot fail is the error `asserts_nothing`.
- Fixture records name their type, state and fields. Unknown fields, and missing required fields, are errors.
- The scenarios share one engine, and its clock only goes forward: the `normal` scenario runs first, on the day it was written for, and the others follow. `next_day` moves to 10:00 in the workspace's time zone on the day it names, `next_hours: {hours: 2}` moves on by whole hours, and `clock_to: {at: "08:30"}` moves to the next 08:30 there (later today, or tomorrow); each runs what fell due on the way.
- `call` and `workflow` steps run against the real engine as the owner. They are blocked when the operation's module is not present. The first one makes real records from the fixtures (`$fixture:<ref>` becomes the record's id); they are put away when the scenario ends.

## Check mistakes and their fixes

The most common errors, what they mean and what to do. Every problem also carries its own `fix`.

| Code | What it means | Fix |
|---|---|---|
| `workflow_not_run` | No scenario runs this workflow. | Add a `workflow` step for it, or a `reply` that starts it. |
| `agent_unscripted`, `answer_shape` | An agent step has no scripted answer, or the answer does not fit its `answer` fields. | Give `answers: {<step>: {...}}` with exactly the declared fields and kinds. |
| `scenario_failed` | A step's expectation did not hold. The message shows what came back. | Read what came back. Fix the playbook if it is wrong, the expectation if it was. |
| `No scripted reply` | A model was asked something no `model` reply matches. | Add a reply whose `when` is words from the question named, with `step` if it is asked more than once. |
| `render_missing_value`, `value_never_given` | A message reads a value nothing gives. | Pass it in `with`, or work it out in code as a metric (`metrics.<id>`). |
| `agent_figures`, `agent_writes_money` | Money, counts or dates come from an agent. | Work them out in code: a query, a rollup or a metric. |
| `choice_changes_nothing`, `hidden_no` | A choice or a `no` goes nowhere, or everywhere the same. | Draw a way out that does what the choice says, or tells the owner. |
| `event_never_fired`, `field_never_filled`, `unused_parameter` | A stage change, field or question nothing uses or makes. | Make it from a workflow step, fill it, read it, or remove it. |
| `offer_unbacked` | An offer line names nothing that delivers it. | Name the step, workflow, routine or billing rule in `by`. |
| `customers_from_own_account`, `unknown_whose` | A client's customers would hear from the business's own mailbox. | Use `from: {whose: {type, id}}` with the client's type. |
| `ungated_send`, `send_without_outreach` | Something leaves without a person seeing it. | Prepare it with `outreach.start`, which holds it for approval. |
| `approve_by_machine` | An agent, permission or step could approve. | Leave approving to the owner. |
| `grant_refused` | A permission would allow too much. | Name tools and every agent with a hand in the work; add limits. |
| `no_repeat_run` | The main workflow is never run twice at once and again after the clock moved on. | Add those steps to the `normal` scenario. |
| `no_prospecting` | Nothing finds customers. | Add a workflow and routine that find and record them. |
| `unread_check`, `reply_kind_ignored`, `unread_intent` | A result or reply is not acted on. | Branch on it, with the unread case going to a person. |
| `part_month` | A monthly price does not say how part months are charged. | Add `part_month` naming a `select` parameter with options `full` and `by_days`. |
| `unbacked_removal` | A message says something was removed, but its workflow removes nothing. | Add the step that removes it, or say only what is really done. |
| `invoice_not_attached`, `invoice_draft_unchecked`, `invoice_incomplete_unchecked` | A letter about an issued invoice goes without the invoice, or attaches it without checking it is not a draft and has nothing missing. | Add `money.document_file` after issuing, a condition that `draft` is false, `format` is `pdf` and `missing` is `empty`, and `files: ["{{ nodes.<step>.output.file_id }}"]` on the sending step. |
| `render_missing_value` on `report.*` | A message reads the report window without `since_last_report`. | Add `since_last_report: true` to the render step. |

When several errors appear, fix the earliest file in the writing order first: one wrong type or message often causes errors in every file that uses it.

## The playbook operations

Agents and workflows use the playbook's own rules through these operations. Each takes `installation`, or `files` when authoring.

- `playbooks.qualify {record | fields}`: the score, reasons and tier, or why the record is disqualified.
- `playbooks.render {message | sequence, step?, record?, with?}`: a filled message, or a refusal naming the missing value. With a sequence and no step, the next step is how many messages outreach has already sent about the record. Nothing is sent.
- `playbooks.run_check {check, record? | text?, with?}`: pass or fail. Judge checks return `needs_judge` with their rubric.
- `playbooks.economics {}`: each formula with the owner's answers.
- `playbooks.metric {metric}`: a metric that a plain query cannot give, such as a share or age bands. Dashboards installed from a playbook read these through it.
- `playbooks.move {record, event, version?}` moves a record after checking the playbook's own guard. Pass the version returned by the read or write you are acting on. A different saved version returns `conflict`.
- `playbooks.bill {period?, record?, rule?, dry_run?, adjust?}`: drafts the owner's invoices for a month that has ended in the workspace's time zone. A record is billed if its rule held at any moment of the month, as the record was then. Each rule, record and month is claimed before it is drafted, so it is drafted once even when a run is interrupted. A price with no readable answer, money in another currency, or a negative quantity is reported to the owner, and everyone else is still billed. Drafts with no tax say "No tax added."
- `playbooks.bill_review {}`: works billed months out again, and tells the owner about payments recorded or refunded since, with `playbooks.bill {adjust: true}` ready. The daily clock runs it too.

Amounts are never written by an agent. A rollup or computed field is written by the engine alone (`written_by: system:market`), the owner included (`engine_field_written`). A money field filled by an agent's step or an agent's answer is the error `agent_writes_money`. A field marked `required_unless_owner` may be left empty only by the owner, on their own word: a payment's bank reference, for example.

## Researching a business honestly

A playbook is only as good as what it knows about the business. Before writing one:

1. **Start from the customer's words, not yours.** Find where they describe the problem: forums, reviews, association newsletters, complaints. Quote a source, or say plainly that you could not find one.
2. **Price the alternatives from their own pages, with a date.** If a price is not published, write "unknown". Never invent one.
3. **Separate fact from estimate.** Every economics assumption names a source, or is marked `estimate` with a note saying how the owner will measure it. A recovery rate, conversion rate or time per task you have not measured is an estimate.
4. **Find the rules before the tactics.** Laws, platform policies, tax and professional boundaries go in `limits`, each with a source and the check that enforces it. Where the work becomes regulated (legal notices, medical advice, financial advice), the playbook prepares the work and stops.
5. **Write down who you turn away.** `not_for` and `disqualify` are as important as the ideal customer.
6. **Use invented people and businesses** in fixtures, samples and examples. Never copy a real customer's records.

The research behind the reference playbook is `docs/research/businesses/overdue-payment-follow-up.md`, and the method is in `docs/research/businesses/method.md`.

## What makes a playbook shallow

The validator refuses these mechanically:

- **Copied text.** Three or more long lines, or a quarter of a file's long lines, matching another playbook (`copied_text`).
- **Steps with no owner or no failure path** (`no_owner`, `no_failure_path`). The same applies to a `how` or `if_fails` shorter than a sentence.
- **Checks that check nothing.** A rule with no expression, a judge with a one-point rubric, or fewer than two rule checks.
- **Scenarios that assert nothing** (`asserts_nothing`), and missing required scenario kinds.
- **Prices given as defaults** (`priced_default`) or written as text (`states_price`).
- **Promises of results** in customer text (`makes_promise`), such as "guaranteed", "100%", "you will recover" or "within 3 days".
- **Thin sections.** Too few sources, metrics, exceptions, checks, messages or first-delivery steps, short instructions, or a sample deliverable under a page (`too_shallow`). The minimums are listed in `docs/guides/playbook-author.md`.
- **Contacting people without outreach** (`send_without_outreach`), and sends without a human step (`ungated_send`).
- **Estimates without a way to measure them** (`unexplained_estimate`), and limits without a source (`unsourced_limit`).

Some things the validator cannot judge. Reviewers should still ask:

- Would a real owner recognise their customer in `business.yaml`?
- Could someone new do each delivery step from `how` alone?
- Does each exception say exactly what to do?
- Would you be comfortable if the customer read every message template?

## Versions and compatibility

- `version` is semver: a fix is a patch, new content is a minor version, and a change to types or parameters is a major version.
- `requires.engine` is a semver range checked against the running engine (`incompatible`).
- `requires.modules` lists the modules the playbook needs. A missing module blocks the operations that need it and is shown at install with what will not work.
- `format` is the version of this file format. This guide describes format 1.

**Updating.** `playbooks.update {installation, path | files, answers?, resolved?, dry_run?}` merges the new version with the version installed and the owner's own copy, line by line. A region both changed differently is a conflict and nothing changes until the owner passes the file as they want it in `resolved`. New questions must be answered. Then each item is saved again over its old id through its owner's operation, new items are made and dropped ones taken away; record types and records stay. If any step fails, everything is put back. `playbooks.rollback {installation}` returns to the version before the last update the same way.
