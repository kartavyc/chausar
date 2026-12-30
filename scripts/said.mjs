#!/usr/bin/env node
// Finds the sentences the engine writes for the owner and lists them as templates.
//
//   node scripts/said.mjs            write ui/src/i18n/said/sentences.json
//   node scripts/said.mjs --check    exit 1 when the committed list is not what the source says
//   node scripts/said.mjs --survey   prose in the source that no sink claims (to find missing sinks)
//
// Nothing in the engine is changed for this. The script reads crates/*/src, leaves out tests, and
// takes a sentence only from a place that is shown to the owner (the SINKS below). That is the whole
// rule for what goes in:
//
//   IN   the message and the recovery of an error (`Error::new/invalid/conflict/unavailable/missing`,
//        `.recovery`, `Error::not_found("thing", ..)`), the title of an operation (`Op::read/write/new`),
//        what an approval or receipt says it is for (`.external(.., summary, ..)`, a `summary` field),
//        and the fields that carry a reason, note, label, cost or help line to a screen. Also the
//        reasons of a policy decision, which a closure hands on (`SCOPED`, kernel/src/policy.rs).
//   OUT  anything meant for an agent, a model, a log or a developer: `.describe(..)` (tool text for
//        agents), prompts, `Error::internal` and `.detail(..)` (logs), SQL, JSON keys, paths, commands,
//        and text built in a variable (no literal to read). A sentence put together from parts
//        (`"Add an agent {who}{more}"`) is left out below as "no fixed text between holes".
//
// A template has holes `{name}`; a literal brace is written `{{` or `}}`, as in Rust. A template with
// holes is only kept when its fixed text is long enough to recognise safely (see `recognisable`).
import {
  readFileSync,
  readdirSync,
  writeFileSync,
  mkdirSync,
  existsSync,
} from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { lex, pair, withoutTests, args } from "./said-lex.mjs";
import { templates } from "./said-expr.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const ROOT = join(here, "..");
export const LIST = join(ROOT, "ui/src/i18n/said/sentences.json");

/** Calls: `Path::name` or `.method`, and the argument that is the sentence. */
export const CALLS = {
  "Error::new": [1],
  "Error::invalid": [0],
  "Error::conflict": [0],
  "Error::unavailable": [0],
  "Error::missing": [1],
  "Verdict::No": [0],
  "Withheld::Never": [0],
  ".recovery": [0],
  "Op::read": [1],
  "Op::write": [1],
  "Op::new": [2],
  // What a person reads before a yes: the label, and a fixed text (docs/design/what-a-yes-covers.md).
  "Shown::new": [0, 1],
  "Shown::change": [0],
  "Shown::money": [0],
  "shown::all_of": [0],
  "chausar_kernel::shown::all_of": [0],
  ".external": [2],
  ".because": [0],
  ".owners_yes": [0],
  ".leave_out": [1, 2],
  // What a person has to decide or do in the job-search service.
  "flags::raise": [5],
  "crate::flags::raise": [5],
  "flags::ask": [4],
  todo: [5],
  "db::todo": [5],
};
/** Where a closure or a variable, not a listed call, hands the sentence on: `say(rule, policy, because)` in policy.rs. */
export const SCOPED = [
  { file: "agents/src/run/routine_report.rs", calls: {}, lets: [], constants: ["REDACTED_REASON"] },
  { file: "agents/src/run/flow/tools.rs", calls: {}, lets: [], constants: ["LIMIT", "FAMILY", "REVIEW", "FAMILY_REVIEW"] },
  { file: "agents/src/run/native.rs", calls: {}, lets: ["message"] },
  { file: "connect/src/meetings/join.rs", calls: {}, lets: ["summary"] },
  { file: "business/src/yes.rs", calls: {}, lets: [], fields: ["detail"] },
  { file: "files/src/forget/drafts.rs", calls: {}, lets: [], fields: ["what"], constants: ["LEGACY_NOTE"] },
  { file: "market/src/catalog/companions.rs", calls: {}, lets: [], constants: ["REVIEW", "CHANGED"] },
  { file: "market/src/engine/billing/binding.rs", calls: {}, lets: [], constants: ["RECONCILE", "REVIEW_ISSUED_FEE"] },
  { file: "connect/src/adapters/mail/folder_management.rs", calls: {}, lets: ["summary"], constants: ["UNCERTAIN"] },
  {
    file: "business/src/privacy/retention.rs",
    calls: {},
    lets: [],
    constants: ["BILLING_DETAILS"],
  },
  { file: "providers/src/acp/turn.rs", calls: {}, lets: ["permission_notice"] },
  { file: "connect/src/poll/mail_folders.rs", calls: {}, lets: ["message"] },
  { file: "agents/src/compact.rs", calls: {}, lets: [], constants: ["COMPACT_DESCRIPTION", "BUDGET_NOTE"] },
  { file: "agents/src/conversation.rs", calls: {}, lets: [], constants: ["RESET_DESCRIPTION", "RESET_NOTICE"] },
  { file: "computer/src/machines/operations.rs", calls: {}, lets: [], constants: ["START_COST"] },
  { file: "agents/src/queue/openai/mcp.rs", calls: {}, lets: [], constants: ["TITLE", "REVOKED"] },
  { file: "server/src/mcp_client/protocol.rs", calls: { problem: [2] }, lets: ["message"] },
  { file: "workflows/src/data_ports.rs", calls: {}, lets: [], constants: ["MESSAGE", "FIX"] },
  { file: "workflows/src/diff.rs", calls: {}, lets: ["typed_line", "pause_line"] },
  { file: "agents/src/gone.rs", calls: {}, lets: [], constants: ["PROVIDER_HISTORY"] },
  { file: "agents/src/session.rs", calls: {}, lets: ["text"] },
  { file: "agents/src/queue/openai.rs", calls: {}, lets: [], constants: ["CLIENT_TITLE", "DISCONNECTED"] },
  { file: "server/src/mcp_client/tasks/callback.rs", calls: { ".describe": [0] }, lets: [] },
  { file: "server/src/mcp_client/tasks/callback/delivery.rs", calls: {}, lets: [], constants: ["UNCONFIRMED"] },
  { file: "server/src/audit_forwarding.rs", calls: {}, lets: [], constants: ["FORWARDING_DESCRIPTION", "DELIVERY_UNCONFIRMED"] },
  { file: "server/src/account/handoff.rs", calls: {}, lets: [], states: ["OfferState"] },
  {
    file: "agents/src/access.rs",
    calls: {},
    lets: [],
    constants: ["ACCESS_CHANGED"],
  },
  { file: "connect/src/inbox/sent.rs", calls: { Some: [0] }, lets: [] },
  { file: "careers/src/applications/vacancy.rs", calls: {}, lets: [], constants: ["MISMATCH", "RECOVERY"] },
  { file: "careers/src/flags.rs", calls: {}, lets: [], returns: ["arrival_check"] },
  { file: "careers/src/lint.rs", calls: { "Finding::block": [1], "Finding::warn": [1] }, lets: [] },
  { file: "careers/src/filter.rs", calls: {}, lets: [], constants: ["UNVERIFIED", "CONTRACT_UNCONFIRMED", "WORLDWIDE_UNCONFIRMED", "NO_REMOTE"] },
  { file: "careers/src/matching.rs", calls: {}, lets: [], constants: ["CHECK_LOCATION", "CHECK_PAY", "NO_EVIDENCE"] },
  { file: "careers/src/sources/fetch.rs", calls: {}, lets: [], constants: ["BOARD_MISSING"] },
  { file: "careers/src/payments.rs", calls: {}, lets: [], constants: ["PAYMENT_PENDING", "PAYMENT_CONFIRMED"] },
  {
    file: "careers/src/review_email.rs",
    calls: {},
    lets: [],
    constants: ["STALE", "UNBOUND", "DIFFERENT"],
  },
  { file: "careers/src/booking_review.rs", calls: {}, lets: [], constants: ["CHECK"] },
  { file: "agents/src/run/deliverables.rs", calls: {}, lets: [], constants: ["DELIVERY_WARNING"] },
  { file: "agents/src/run/turn.rs", calls: {}, lets: [], constants: ["TEAMMATE_FILES_RECEIPT"] },
  // Left on a question card that nobody can answer any more.
  { file: "agents/src/own/question.rs", calls: {}, lets: [], constants: ["CLOSED"] },
  { file: "agents/src/own/private_input.rs", calls: {}, lets: [], constants: ["NOTICE"] },
  { file: "agents/src/own/saved_account.rs", calls: {}, lets: [], constants: ["EXPIRED", "CHOSEN", "DECLINED"] },
  { file: "agents/src/own/local_file.rs", calls: {}, lets: [], constants: ["EXPIRED", "SUBMITTED", "DECLINED"] },
  { file: "agents/src/incoming_call.rs", calls: {}, lets: [], constants: ["SUMMARY"] },
  { file: "agents/src/run/paid_media.rs", calls: {}, lets: [], constants: ["STILL_OPEN"] },
  { file: "agents/src/queue/channel_routing.rs", calls: {}, lets: ["headline"] },
  {
    file: "agents/src/queue/channel_routing/automatic.rs",
    calls: {},
    lets: ["headline"],
    constants: ["SAMPLE", "STALE", "FAILED"],
    states: ["RouteState"],
  },
  { file: "kernel/src/policy.rs", calls: { say: [2] }, lets: ["why", "asks"], constants: ["NO_PERMISSION"] },
  {
    file: "kernel/src/review.rs",
    calls: {},
    lets: [],
    constants: ["ALLOWED", "ASKED", "EXHAUSTED", "MALFORMED", "CHANGED", "INVALID_SETTINGS"],
  },
  // "3 items, 4 MB": how much an "all of it" call takes away.
  { file: "kernel/src/shown.rs", calls: {}, lets: ["count"] },
  // The owner reviews changes on the original engine and follows up on undelivered invoices.
  { file: "market/src/install/mod.rs", calls: {}, lets: [], states: ["InstallState"] },
  { file: "market/src/install/update/journal.rs", calls: {}, lets: ["error"] },
  {
    file: "market/src/catalog/preview.rs",
    calls: { "kinds::needs": [0, 1], "kinds::working": [0], "kinds::broken": [0, 1] },
    lets: [],
  },
  { file: "market/src/catalog/content.rs", calls: {}, lets: [], constants: ["SETUP_CHANGED"] },
  {
    file: "market/src/catalog/kinds.rs",
    calls: { needs: [0, 1], working: [0], broken: [0, 1] },
    lets: [],
  },
  { file: "market/src/engine/billing.rs", calls: {}, lets: [], fields: ["title"] },
  {
    file: "market/src/engine/billing/delivery/letters.rs",
    calls: {},
    lets: [],
    constants: ["REVIEW_RECIPIENT", "REVIEW_DELIVERY", "REVIEW_DRAFT", "RETIRED"],
  },
  // The labels of a playbook's parts and steps, chosen by a `match`, and its author's own texts.
  {
    file: "market/src/install/yes.rs",
    calls: { theirs: [0] },
    lets: ["label"],
  },
  {
    file: "market/src/install/update/switchkar.rs",
    calls: {},
    lets: [],
    constants: ["REASON", "REVIEW"],
  },
  {
    file: "market/src/job_search_fee/release.rs",
    calls: {},
    lets: [],
    constants: ["NEEDS_LINK"],
  },
  // What sharing finds in a text: `add(path, kind, text, ..)`, and a line the owner answers for.
  {
    file: "market/src/catalog/custom.rs",
    calls: { add: [2], ask: [0] },
    lets: [],
  },
  // Why a message to a candidate did not go, or still waits.
  { file: "careers/src/messages.rs", calls: { Err: [0] }, lets: ["what", "words"] },
  {
    file: "careers/src/notices.rs",
    calls: { done: [1], hand_over: [4], settle: [5] },
    lets: ["what"],
  },
  { file: "careers/src/templates.rs", calls: {}, lets: ["words"] },
  { file: "careers/src/strangers.rs", calls: {}, lets: ["why"] },
  { file: "careers/src/topics.rs", calls: {}, lets: ["words"] },
  { file: "careers/src/approach.rs", calls: {}, lets: ["words"] },
  {
    file: "careers/src/approach_consent.rs",
    calls: {},
    lets: [],
    constants: ["MISSING", "ATTACHMENTS", "DIRECT_RECOVERY"],
  },
  { file: "careers/src/contacts.rs", calls: {}, lets: ["what"] },
  { file: "careers/src/old_mail.rs", calls: {}, lets: ["line"] },
  { file: "careers/src/inbound.rs", calls: {}, lets: ["words", "what"] },
  // Why a question about somebody who was forgotten was taken back.
  { file: "kernel/src/forget/asked.rs", calls: {}, lets: ["why"] },
  // What running beside the old service holds against it, and where the move stands.
  { file: "careers/src/shadow/compare.rs", calls: { line: [0], blind: [0, 2] }, lets: ["what"] },
  { file: "careers/src/shadow/lists.rs", calls: { differ: [0] }, lets: [] },
  { file: "careers/src/machines.rs", calls: {}, lets: [], states: ["ShadowState", "CutoverState"] },
  // Why the owner has the computer again: `advance(c, ws, event, reason)`.
  { file: "computer/src/ops.rs", calls: { advance: [3] }, lets: [] },
  // Why an act on a page about money is asked about as paying.
  { file: "browser/src/ops.rs", calls: { pay: [0] }, lets: [] },
  // An insight's title and words, and the name of its step, as the detectors write them.
  { file: "business/src/detectors.rs", calls: { find: [4, 5], suggest: [0], draft: [3] }, lets: [] },
  { file: "business/src/detectors_work.rs", calls: { finding: [4, 5], step: [0] }, lets: [] },
  // A watched thing's title, and what its last look says.
  { file: "business/src/watch.rs", calls: {}, lets: ["said", "note", "n", "why"] },
  { file: "business/src/watch/stock.rs", calls: {}, lets: ["note"], constants: ["TITLE", "WAKE_DETAIL"] },
];
/** Struct and JSON fields (`summary: ..`, `"why": ..`) whose value is shown to the owner. */
export const FIELDS = new Set([
  "summary",
  "why",
  "because",
  "note",
  "reason",
  "label",
  "enables",
  "words",
  "cost",
  "cost_note",
  "key_help",
  "steps",
  "how",
  "caution",
  "before",
  "problem",
  "next_step",
]);

/** Fewest letters (and two words) of fixed text a template with holes needs before a sentence is matched to it. */
export const MIN_FIXED_LETTERS = 8;

/** The fixed parts of a template, the names of its holes, and unescaped braces. */
export function parts(text) {
  const fixed = [""];
  const holes = [];
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "{" && text[i + 1] === "{")
      ((fixed[fixed.length - 1] += "{"), i++);
    else if (c === "}" && text[i + 1] === "}")
      ((fixed[fixed.length - 1] += "}"), i++);
    else if (c === "{") {
      const end = text.indexOf("}", i);
      holes.push(text.slice(i + 1, end));
      fixed.push("");
      i = end;
    } else fixed[fixed.length - 1] += c;
  }
  return { fixed, holes };
}

/** Endings of domains and files, so `aistudio.google.com` and `key.json` are no operations, as `agents.list` is. */
const DOMAIN_ENDINGS =
  /^(com|org|io|ai|dev|net|tech|in|co|app|me|so|gov|edu|json|jsonl)$/;
/** Text that names an operation or shows code is written for an agent or a developer, not the owner. */
export function forAgents(text) {
  if (/`/.test(text) || /\{\{|\}\}/.test(text)) return true;
  for (const m of text.matchAll(/\b([a-z][a-z_]{2,})\.([a-z][a-z_]{2,})\b/g))
    if (!DOMAIN_ENDINGS.test(m[2])) return true;
  return false;
}

/** Why a template cannot be recognised safely, or null when it can. */
export function unrecognisable(text) {
  if (forAgents(text))
    return "names an operation or shows code: written for an agent";
  const { fixed, holes } = parts(text);
  if (!holes.length) return /[A-Za-z]/.test(text) ? null : "no letters";
  for (let i = 1; i < fixed.length - 1; i++)
    if (fixed[i] === "") return "no fixed text between two holes";
  const words = fixed.join(" ").match(/[A-Za-z]+/g) ?? [];
  if (words.join("").length < MIN_FIXED_LETTERS || words.length < 2)
    return "too little fixed text";
  return null;
}

const walk = (d) =>
  readdirSync(d, { withFileTypes: true }).flatMap((f) =>
    f.isDirectory()
      ? f.name === "tests" || f.name === "testkit"
        ? []
        : walk(join(d, f.name))
      : f.name.endsWith(".rs") && !/(^|_)tests?\.rs$|^testkit/.test(f.name)
        ? [join(d, f.name)]
        : [],
  );

/** Every sentence of one source file: [{ text, sink }] and how many values were not literals. */
export function scan(src, file = "") {
  // A few files have a local closure or variable that carries the sentence to the owner.
  const scoped = SCOPED.find((x) => file.endsWith(x.file));
  const tk = withoutTests(lex(src));
  const m = pair(tk);
  const out = [];
  let dynamic = 0;
  const take = (from, to, sink) => {
    const r = templates(tk, m, from, to);
    dynamic += r.dynamic;
    for (const text of r.templates) out.push({ text, sink });
  };
  for (let i = 0; i < tk.length; i++) {
    const t = tk[i];
    // Calls: `A::b(` and `.b(`
    if (t.k === "id" && tk[i + 1]?.v === "(") {
      const key =
        tk[i - 1]?.v === "::"
          ? `${tk[i - 2]?.v}::${t.v}`
          : tk[i - 1]?.v === "."
            ? `.${t.v}`
            : // A function called by its own name, such as `todo(..)`.
              Object.hasOwn(CALLS, t.v)
              ? t.v
              : null;
      if (key === "Error::not_found") {
        const ps = args(tk, m, i + 1);
        const [a, b] = ps[0] ?? [0, 0];
        if (b - a === 1 && tk[a].k === "str")
          out.push({ text: `That ${tk[a].v} no longer exists.`, sink: key });
        else dynamic++;
        continue;
      }
      const indexes = key && (CALLS[key] ?? scoped?.calls[key]);
      if (indexes) {
        const ps = args(tk, m, i + 1);
        for (const idx of indexes)
          if (ps[idx]) take(ps[idx][0], ps[idx][1], key);
        continue;
      }
    }
    if (
      scoped &&
      t.k === "id" &&
      tk[i + 1]?.v === "(" &&
      tk[i - 1]?.v !== "." &&
      tk[i - 1]?.v !== "::" &&
      scoped.calls[t.v]
    ) {
      const ps = args(tk, m, i + 1);
      for (const idx of scoped.calls[t.v])
        if (ps[idx]) take(ps[idx][0], ps[idx][1], `${scoped.file} ${t.v}`);
      continue;
    }
    // A helper can return the same owner-facing sentence for several paths.
    if (t.v === "fn" && scoped?.returns?.includes(tk[i + 1]?.v)) {
      let body = i + 2;
      while (body < tk.length && ![";", "{"].includes(tk[body].v)) body++;
      if (tk[body]?.v === "{" && m[body] > body)
        take(body + 1, m[body], `${scoped.file} ${tk[i + 1].v}`);
      continue;
    }
    // A shared policy explanation can appear on screen via more than one path.
    if (t.v === "const" && scoped?.constants?.includes(tk[i + 1]?.v)) {
      const name = tk[i + 1].v;
      let equals = i + 2;
      while (equals < tk.length && ![";", "="].includes(tk[equals].v)) equals++;
      if (tk[equals]?.v === "=" && tk[equals + 1]?.k === "str")
        take(equals + 1, equals + 2, `${scoped.file} ${name}`);
      continue;
    }
    if (
      scoped &&
      t.v === "let" &&
      scoped.lets.includes(tk[i + 1]?.v) &&
      tk[i + 2]?.v === "="
    ) {
      let from = i + 3;
      // a closure: the sentence is what follows its parameters `|p: &Policy|`
      if (tk[from]?.v === "|")
        from = tk.findIndex((x, j) => j > from && x.v === "|") + 1;
      let to = from;
      while (to < tk.length && tk[to].v !== ";")
        to =
          tk[to].k === "p" && "([{".includes(tk[to].v) && m[to] >= 0
            ? m[to] + 1
            : to + 1;
      take(from, to, `${scoped.file} ${tk[i + 1].v}`);
      continue;
    }
    // A machine's states, where a screen shows their words: `Frozen = "frozen" ("Old system stopped.")`
    if (t.v === "states" && scoped?.states?.includes(tk[i + 1]?.v) && tk[i + 2]?.v === "{") {
      for (let j = i + 3; j < m[i + 2]; j++)
        if (tk[j].v === "(" && tk[j + 1]?.k === "str" && tk[j + 2]?.v === ")")
          take(j + 1, j + 2, `${scoped.file} ${tk[i + 1].v}`);
      i = m[i + 2];
      continue;
    }
    // Fields: `name: value` and `"name": value`
    const isField =
      (t.k === "id" &&
        (FIELDS.has(t.v) || scoped?.fields?.includes(t.v)) &&
        tk[i + 1]?.v === ":" &&
        tk[i + 2]?.v !== ":" &&
        tk[i - 1]?.v !== ":") ||
      (t.k === "str" &&
        !t.byte &&
        (FIELDS.has(t.v) || scoped?.fields?.includes(t.v)) &&
        tk[i + 1]?.v === ":" &&
        tk[i + 2]?.v !== ":");
    if (isField) {
      let to = i + 2;
      while (to < tk.length) {
        const x = tk[to];
        if (x.k === "p" && "([{".includes(x.v)) {
          to = m[to] < 0 ? to + 1 : m[to] + 1;
          continue;
        }
        if (
          x.v === "," ||
          x.v === ")" ||
          x.v === "}" ||
          x.v === ";" ||
          x.v === "]"
        )
          break;
        to++;
      }
      take(i + 2, to, `field ${t.v}`);
    }
  }
  return { sentences: out, dynamic };
}

/** The whole list, from the source under `root`. */
export function extract(root = ROOT) {
  const crates = readdirSync(join(root, "crates"), { withFileTypes: true })
    .filter(
      (d) => d.isDirectory() && existsSync(join(root, "crates", d.name, "src")),
    )
    .map((d) => d.name)
    .toSorted();
  // Two sentences that differ only in what the holes are called are one sentence: the first of them,
  // alphabetically, stands for both (the screens match on the shape, so either spelling reads the same).
  const shapeOf = (text) => {
    const seen = new Map();
    return text.replace(/(\{\{|\}\})|\{(\w+)\}/g, (m, brace, name) =>
      brace ? m : `{#${seen.get(name) ?? seen.set(name, seen.size).get(name)}}`,
    );
  };
  const owner = new Map(); // text -> first crate (alphabetical) that writes it
  const byShape = new Map(); // shape -> text standing for it
  let dynamic = 0;
  const sinks = {};
  for (const c of crates) {
    for (const f of walk(join(root, "crates", c, "src"))) {
      const r = scan(readFileSync(f, "utf8"), f);
      dynamic += r.dynamic;
      for (const { text, sink } of r.sentences) {
        const shape = shapeOf(text);
        const known = byShape.get(shape);
        if (known === undefined || text < known) {
          if (known !== undefined) {
            // keep the crate of whichever crate wrote the earliest of the two
            const was = owner.get(known);
            owner.delete(known);
            owner.set(text, was < c ? was : c);
          } else owner.set(text, c);
          byShape.set(shape, text);
        } else if (c < owner.get(known)) owner.set(known, c);
        sinks[sink] = (sinks[sink] ?? 0) + 1;
      }
    }
  }
  const kept = [];
  const left_out = [];
  for (const [text, crate] of owner) {
    const why = unrecognisable(text);
    (why ? left_out : kept).push(why ? { text, crate, why } : { text, crate });
  }
  const by = (a, b) => (a.text < b.text ? -1 : a.text > b.text ? 1 : 0);
  return {
    kept: kept.toSorted(by),
    left_out: left_out.toSorted(by),
    stats: { dynamic, sinks },
  };
}

const json = (d) =>
  JSON.stringify({ kept: d.kept, left_out: d.left_out }, null, 2) + "\n";

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const mode = process.argv[2];
  const d = extract();
  if (mode === "--check") {
    const same =
      existsSync(LIST) &&
      JSON.stringify(JSON.parse(readFileSync(LIST, "utf8"))) ===
        JSON.stringify({ kept: d.kept, left_out: d.left_out });
    console.log(
      same
        ? "the list is current"
        : "the list is out of date: run node scripts/said.mjs",
    );
    process.exit(same ? 0 : 1);
  }
  mkdirSync(dirname(LIST), { recursive: true });
  writeFileSync(LIST, json(d));
  console.log(
    `kept ${d.kept.length}, left out ${d.left_out.length}, not literal ${d.stats.dynamic}`,
  );
  console.log(d.stats.sinks);
}
