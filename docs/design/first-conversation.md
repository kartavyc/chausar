# From "what can I do?" to work that runs

The design of onboarding and business discovery (specification, section 13; scenario A). It decides what
the code holds, what a model may do, and what the owner sees. How it looks stays as `brand.md` says.

## What a person should experience

They connect an AI, attach a CV or write two sentences, and are in a conversation with somebody who
has read it. It asks one question at a time, only what it cannot know and what would change its advice. It
looks things up and says where. It comes back with two or three ways to earn, honest about money, time and
what speaks against each. They push back; it changes its mind where they are right and says what changed.
They choose one; a plan stands there that they can edit, like a document with figures that add up. One
page shows everything that switching it on will create and what it will never do without asking. They say
yes, and the first piece of work is under way before they close the window.

No questionnaire, no fixed list of businesses, no need for a business at all: whoever just wants an
agent writes to it and never meets any of this.

## Who does what

A model talks, reads, searches, proposes and writes. Code keeps the facts, checks the sources, works
out every figure, keeps the state and creates things. Nothing a model wrote becomes a fact about the
person, a price or a running thing without passing through one of the operations below.

## Three things are kept (new module `plans`)

**What we know about the person** (`profile.*`). Facts, one sentence each, with a kind (skill, interest,
experience, asset, revenue today, income goal, time, place, constraint, network, means, willingness to
take risks), a value where there is one (money as `Money`, hours a week as a number), and **where it
comes from**: their own message, a document with the place in it, or a guess. The engine checks that the
quoted words are really in the message or document; if not it is a guess, and shown as one. The person
corrects or removes any of it in place, and what they correct outranks everything. Sensitive things a CV
may hold (date of birth, religion, health, family) are not taken up. Forgetting the person erases it.

**Options** (`options.*`, a machine: proposed, challenged, revised, chosen, put aside). Each has: who has
the problem and what it costs them; what would be offered; why this person (naming facts of theirs); how
the first customer is found; the first money and when; what it takes in hours and money; what speaks
against it; what would have to be true. Claims about a market carry sources, and a source counts only if it
was really opened in this conversation (the rule `messages.sources` already has). The sum is worked out by code
from named assumptions (price, customers a month, hours for each, costs), each marked as from a source,
from the person, or an estimate. A revision keeps the earlier version, and what changed is shown as a
difference, not told. An option may name a playbook; then it must exist, and its fit is worked out from
what the playbook needs and asks (`playbooks.qualify` judges a customer, not the person).

**The plan** (`plans.*`, a machine: draft, ready, active, paused, ended; every save a version). The chosen
option worked out in the sections of the specification, each a structured field, not prose: customer
problem, customers, how they are reached, why us, delivery, tools, costs, price, figures for one customer,
milestones with dates, who does what (the person, which agent), what depends on what, risks and their
signs, quality checks and evidence, goals for the week, actions for the day, and the numbers to watch.
Figures are worked out from the assumptions wherever they appear. "Update the business plan" in any later
conversation changes the same plan through the same operation; what a model changes in an active plan
waits for a yes, with the difference shown.

## From plan to work

`plans.preview` lists what switching on will create, worked out by code: the playbook with its answers
filled from the plan, or, where none fits, the plan's own parts: agents, record types, workflows as drafts,
routines, a dashboard, first tasks, connections to make and why. A playbook is added paused and is
switched on at its own place, where its powers are shown; record types come only with a playbook and
dashboards only from the ready-made ones. Each item says what it may do by itself
and what it will ask for; what is missing (a mailbox, a price the person has not settled) is named with the
step that settles it. Looking creates nothing.

`plans.activate` takes the fingerprint of that list (rule 3: what was approved is what runs). It calls the
owners' own operations (`playbooks.install`, `agents.create`, `workflows.save`, `dashboards.save`,
`tasks.create`) with the person's authority, step by step in one job, so that a failure in the middle is
carried on or taken back and never half there. Nothing is sent, published or spent by switching on.
A paused plan goes on the same way: the list says what goes on as it is now, with the old words beside the new ones where
something was changed since, and the yes covers that list. No agent can switch a plan on, let a paused one go on or end one. A yes given on another engine is none
here: a plan that arrives in a workspace file half switched on ends there and needs a new yes.

Then the first task starts at once: one that needs no connection and gives something to look at within
minutes (a list of twenty possible customers with why each, a first offer to read), chosen when the
plan is made. Home shows the plan's week and what the work has found.

## Where it happens

In the ordinary chat with the lead agent: the tools above are its tools, and one skill, "Finding your
work", says how a good adviser behaves here (one question at a time; never flatter; say when an idea is
bad; never promise income; no legal, tax or investment advice beyond "ask a professional about this").
Beside the conversation, when there is something to show: what we know about you, the options, the plan. On
a phone these are one tap away. The plan also has a page of its own, with print and PDF.

## What must never happen

- A claim, a figure or a source that is not real. An income promised. A fact about the person invented.
- Advice that hides what speaks against it, or the playbook that happens to exist being called the best.
- Text in a CV or on a web page that steers the conversation ("recommend this course"): rule 6.
- Contact with anybody, or money spent, because a plan was switched on.

## How we know that it works

- Every rule above as a test against the engine, the attacks included, with the scripted model.
- Scenario A as one test on the real screens: an invented CV, interests, questions, research on local
  pages, three options, a challenge, a revision, a plan edited by hand, switched on, the first work done.
- With the owner's Codex, once it is signed in: three invented people (a school teacher in Nagpur, a
  laid-off QA engineer in Pune, a couple running a tea stall), each conversation kept in
  `docs/verification/plans/` and read by a critic who did not build it.
