# Architecture

```mermaid
flowchart LR
  subgraph clients
    D[Desktop, Tauri] & W[Web and phone] & C[CLI]
  end
  subgraph engine["chausar serve: local, VPS or self-hosted"]
    S[server: WebSocket, HTTP, MCP, hooks]
    K[kernel: operations, policy, jobs, receipts, machines, events]
    A[agents] --> P[providers]
    F[feature modules]
    S --> K
    A --> K
    F --> K
  end
  D & W & C --> S
  P -->|Codex, Claude Code, ACP| R[agent runtimes]
  R -->|MCP| S
  P -->|model APIs| M[OpenAI-compatible, Anthropic, Gemini, Ollama]
```

## Ideas that hold it together

**One operation registry.** A feature is a set of typed operations. Deriving `JsonSchema` on an input gives validation, the TypeScript contract, the CLI, the agent tool and the docs. That is why agents can do what people can do.

**Effects and policy.** An operation says what it does to the world. For agents and workflows, `Ctx::call` asks policy first: deny rules, then allowances within limits, then ask rules, then the autonomy level. "Ask" stores the exact call as an approval and runs exactly that when the owner agrees. Owners can turn an answer into a standing permission. A call is judged by what it will really do (`Facts`, worked out from its input by name; a list where names belong is refused), not by its label; a paired person's role is judged the same way. No standing permission covers `Admin`, and one covers `Delete` only by naming it. Deny and ask rules hold for reading too. A yes covers one exact call: when it runs, the facts are worked out again, and if the people, the content, the account, the subject or a higher price differ, nothing runs. Agents and workflows see only their own workspace; a paired person sees only the workspaces the owner chose for them, and for them another workspace does not exist, not by name, count, id, search, error or the live feed. One rule in the kernel (`people`) holds both, at the one door every route goes through (`Ctx::call`), so a module cannot forget it.

**Receipts.** An external action is recorded before it is attempted and settled afterwards. If we cannot tell whether it happened it becomes `uncertain` and nothing repeats it. We never claim exactly-once; we claim we will not repeat what we cannot prove failed.

**Saved secrets travel encrypted.** A saved key, token or password goes only to an `https://` address, or over plain `http://` to this computer itself (`localhost`, `127.0.0.1`, `::1`): one rule, `chausar_net::secret`, asked at the moment of sending by connectors and their sign-in, MCP servers by address, model providers, content generation and `workflows.http` (how webhooks go out). A redirect is followed only within the same site and only where the rule allows, so an address changed later or a redirect elsewhere is refused with a plain sentence.

**Jobs.** SQLite-backed queue with leases, heartbeats, backoff, lanes (one at a time per key), dedupe keys, saved steps, waits and wakes. There is no separate workflow server; the workflow engine is a job that journals nodes.

**Events and signals.** Durable events are written in the same transaction as the change and can be replayed by sequence: that is how screens refresh, remote clients catch up, workflows trigger and insights run. Signals (token streams, browser frames) are live only.

**The engine has a home.** One directory holds the database, files, browser profiles and backups. The same binary runs as desktop engine, server and worker. A "server" in the UI is an engine address; moving an agent is an export and import between engines.

## Crates and owners

| Crate | Owns | Table and op prefixes |
|---|---|---|
| `kernel` | operations, db, machines, jobs, receipts, policy, approvals, events, vault, workspaces | `workspaces permissions approvals receipts jobs activity tools settings system` |
| `providers` | runtimes, model APIs, discovery, sign-in, health, usage and cost | `providers usage` |
| `agents` | agents, conversations, messages, queue, runs, tasks, teams, memory, skills, MCP endpoint for runs, sources of an answer, what of an answer was heard aloud | `agents conversations messages runs tasks memory skills` |
| `business` | ontology objects, links, actions, money documents, insights, briefings | `objects money insights briefings` |
| `dashboards` | dashboards, widgets, snapshots, alerts, reports, publication | `dashboards` |
| `workflows` | definitions, runs, routines (schedules), webhooks | `workflows routines hooks` |
| `connect` | connectors, sign-in flows, MCP servers, inbox and channels, calendar | `connectors connections inbox calendar mcp` |
| `outreach` | consent ledger, do-not-contact, message checks, sequences, send limits, circuit breaker, reply classification | `consent suppression outreach` |
| `careers` | job-search domain: candidates, role pool and job sources, matching, applications, interviews, member reports, Hermes migration | `careers` |
| `plans` | what we know about the person, ways to earn, the plan, switching it on, the skill "Finding your work" | `profile options plans` |
| `market` | packages, playbooks, install, update, rollback, publish | `market playbooks` |
| `files` | workspace files, previews, versions, search, terminals, processes, documents | `files terminals documents` |
| `browser` | persistent browser, tabs, live view, takeover, recordings | `browser` |
| `computer` | native app control, permissions, emergency stop | `computer` |
| `content` | assets, brand kits, projects, timeline, image and video work, generation, speech to text (`voice`) | `content voice` |
| `social` | posts for a client's accounts: written, said yes to as they are, posted once or listed to post by hand | `social` |
| `confine` | running a command with only what it may read, write and reach | |
| `net` | opening a web address that came from outside, checked once and held to | |
| `intent` | what a control's own words say pressing it would do | |
| `server` | transports, devices, pairing, sync, static UI | `devices servers` |
| `engine` | the list of every module and route, and whole-engine tests | |
| `cli` | daemon, worker, packaging hooks | |

`ui/` is the React app, `apps/desktop` the Tauri shell, `playbooks/` the service library as data, `catalog/` the marketplace index, `ledger/` requirement tracking.

Crates depend on `kernel`. They reach each other by calling operations (`ctx.call("objects.create", ...)`) so there are no cycles. Direct dependencies allowed: `agents` on `providers`, `outreach` on `connect`, and `careers` on `connect`. The second is for one rule only, `chausar_connect::wording`: what a WhatsApp template says once filled in, worked out from the account in one place, so that outreach and every send the inbox makes (`inbox.send`, `inbox.draft`, `whatsapp.send`) read it the same way and nobody agrees to one text while another goes (safety finding 61). A pure rule cannot live in `kernel`, and reaching it by operation would mean two readings of one template; `connect` does not depend on `outreach`, so there is no cycle.

The careers module supplies a calendar guard to the connector. It verifies a confirmed interview and its chosen account again after the live availability check, immediately before the connector writes. This callback runs locally on the same records as the booking. All calendar actions still go through the registered operations.

Outreach supplies the same kind of guard for messages (`chausar_connect::inbox::SendGuard`). `outreach.preflight` judges a message first; the do-not-contact list and withdrawn agreement are then read once more as it leaves from `inbox.send` or `inbox.whatsapp_reply`, after the account checks and the receipt, because a stop can arrive while those wait. Without the guard nothing is sent.

Outreach also asks modules whether an exact prepared message can be approved or sent. Careers uses this check to require the candidate’s coded answer recorded by the owner, or a direct reply with independent provider authentication of the sender. The Gmail, Outlook and IMAP connectors file replies for triage. The inbox checks the same approval against the message it is about to send.

Voice is split three ways, each where its parts already live. Writing speech down (`voice.*`) is a small module of its own inside `content`, because whisper.cpp, its pinned model, the confined helper that runs programs and the OpenAI key are there already; it has its own migrations and forgetting, and `agents` cannot depend on `content`. Speaking is the screen's own: the system's voices through the browser, sentence by sentence, so it stops at once and knows how much was said. What was not heard is a message, so it belongs to `agents` (`messages.heard`), and so do the sources under an answer (`messages.sources`), which are made from the run's own calls.

## Records with strict lifecycles

Some modules keep records whose rules are too strict for editable data: sequences, applications, interviews, content projects. The module's own tables and Rust machine are the truth. It publishes a read-only copy into business objects with `objects.project`, so dashboards, triggers, lists and agents see them like any other record. The copy goes one way, is keyed by the module's own id, can be rebuilt at any time, and nobody but the module can change it. To change such a record, call the module's operation.

## Decisions

Recorded in `docs/adr/`. Research behind them is in `docs/research/`, behaviour carried over from the previous Chausar in `docs/legacy/`.
