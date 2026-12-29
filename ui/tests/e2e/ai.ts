/**
 * A stand-in for a company's AI, on this computer, that speaks OpenAI's Responses API. It lets the
 * real engine go through good and bad days without an account: a refused key, one without credit, a
 * slow answer, a tool call, and going away in the middle of a sentence.
 */
import { type IncomingMessage, type Server, type ServerResponse, createServer } from "node:http";
import { listenLocal } from "./loopback";

export const KEYS = { good: "good-test-key", noCredit: "no-credit-test-key", wrong: "wrong-test-key" };
type Tool = { name: string; input: Record<string, unknown> };
export type Answer = { text?: string; tool?: Tool; slow?: boolean };
/** What it does when the person's newest message has these words: one step for each request, each with
 * what the tools of the steps before gave back. */
export type Turn = {
  when: string;
  steps: ((out: unknown[], disconnected: AbortSignal) => Answer | Promise<Answer>)[];
};
type Body = { model: string; input: unknown; tools?: { name?: string }[] };

const LIST = Array.from({ length: 60 }, (_, i) => `Line ${i + 1} of the list you asked for.`).join(" ");
/** The step of a longer turn that comes next, when one was written for the newest message. */
function step(body: Body, turns: Turn[], disconnected: AbortSignal): Answer | Promise<Answer> | undefined {
  const items = Array.isArray(body.input) ? (body.input as Record<string, unknown>[]) : [];
  const text = (i: number) => JSON.stringify(items[i]).normalize();
  for (const turn of turns.toReversed()) {
    const words = JSON.stringify(turn.when).slice(1, -1).normalize();
    const at = items.findLastIndex((x, i) => x.role === "user" && text(i).includes(words));
    if (at < 0 || items.slice(at + 1).some((x) => x.role === "assistant" && x.type === "message")) continue;
    const out = items.slice(at).filter((x) => x.type === "function_call_output");
    const given = out.map((x) => {
      const said = typeof x.output === "string" ? x.output : JSON.stringify(x.output);
      try {
        return JSON.parse(said) as unknown;
      } catch {
        return said;
      }
    });
    const next = turn.steps[out.length];
    if (next) return next(given, disconnected);
  }
  return undefined;
}
/** What it says to the newest words in the conversation. */
function reply(body: Body): Answer {
  const items = Array.isArray(body.input) ? (body.input as Record<string, unknown>[]) : [];
  const last = items.at(-1) ?? {};
  const said = JSON.stringify(last);
  if (last.type === "function_call_output") return { text: "I have asked. It goes ahead when you say yes." };
  const whole = JSON.stringify(body);
  // The overdue-payment desk (playbook.spec.ts): what a client's reply means, and the invoices it confirms.
  if (whole.includes("Someone outside answered a message we sent them")) {
    const named = /may write to the contacts for ([^.]*)\./.exec(whole)?.[1];
    return {
      text: JSON.stringify(
        named
          ? {
              intent: "confirms_contacts",
              summary: `They confirm the contacts for ${named}.`,
              asks_to_stop: false,
            }
          : { intent: null, summary: "They wrote back.", asks_to_stop: false },
      ),
    };
  }
  if (whole.includes("Give the invoice numbers they confirmed"))
    return {
      text: JSON.stringify({
        numbers: /confirm the contacts for ([^.]*)\./.exec(whole)?.[1]?.match(/[A-Z]+-\d+/g) ?? [],
      }),
    };
  // Drafting a dashboard (dashboards.draft): one widget that works and one over a kind that does not exist.
  if (whole.includes("Design a dashboard as JSON"))
    return {
      text: JSON.stringify({
        title: "Leads at a glance",
        pages: [
          {
            title: "Leads",
            widgets: [
              { kind: "stat", title: "All leads", query: { type: "lead", group_by: [], measures: [] } },
              {
                kind: "bar",
                title: "Leads by source",
                query: {
                  type: "lead",
                  group_by: [{ field: "source" }],
                  measures: [{ fn: "count", as: "leads" }],
                },
              },
              { kind: "stat", title: "Unicorns", query: { type: "unicorn" } },
            ],
          },
        ],
      }),
    };
  if (said.includes("connection test")) return { text: "ready" };
  if (said.includes("Grade how well one job fits one candidate")) return { text: grade(said) };
  if (said.includes("Prepare a candidate for an interview")) return { text: prep(said) };
  if (said.includes("Plan a marketing campaign")) return { text: JSON.stringify(CAMPAIGN) };
  if (said.includes("long list")) return { text: LIST, slow: true };
  if (said.includes("sum up the price list"))
    return {
      text: [
        "## Price list",
        "",
        "Prices for **this week**, with one *change*:",
        "",
        "| Sweet | Price |",
        "| --- | ---: |",
        "| Ladoo | ₹ 400 |",
        "| Barfi | ₹ 520 |",
        "",
        "- Ladoo stays the same",
        "- Barfi is up by ₹ 20",
        "",
        "```js",
        "const total = 400 + 520;",
        "```",
        "",
        "Read the `rate card` for more.",
      ].join("\n"),
    };
  if (said.includes("we close on Mondays"))
    return {
      tool: {
        name: "memory.save",
        input: {
          text: "The shop is closed on Mondays.",
          subject: "shop.closed_day",
          source: "owner",
          quote: "we close on Mondays",
        },
      },
    };
  if (said.includes("pack orders better"))
    return {
      tool: {
        name: "skills.save",
        input: {
          name: "pack-orders",
          description: "Pack a sweet order so nothing breaks on the way",
          body: "1. Line the box with paper.\n2. Put the heavy boxes at the bottom.\n3. Tape every side twice.",
          why: "Two boxes broke last week because only the top was taped.",
        },
      },
    };
  if (said.includes("keep a stock count"))
    return {
      tool: {
        name: "skills.save",
        input: {
          name: "count-stock",
          description: "Count what is on the shelves each evening",
          body: "1. Count each shelf.\n2. Write the numbers in the stock sheet.",
          why: "We ran out of boxes twice.",
        },
      },
    };
  if (said.includes("which colour"))
    return {
      tool: {
        name: "messages.ask",
        input: { question: "Which colour for the sweet boxes?", options: ["Gold", "Red"] },
      },
    };
  if (said.includes("plan the shelf move"))
    return {
      tool: {
        name: "runs.plan",
        input: {
          steps: [
            { text: "Count what is on the shelf", state: "active" },
            { text: "Write the new places in the stock sheet", state: "pending" },
          ],
        },
      },
    };
  if (said.includes("look at my files")) return { tool: { name: "files.read", input: { path: "note.txt" } } };
  if (said.includes("stop asking me"))
    return {
      tool: {
        name: "permissions.save",
        // The title is the agent's own, and says much less than the rule does.
        input: {
          policy: { title: "Save a little time on reminders", rule: "allow", scope: { tools: ["*"] } },
        },
      },
    };
  if (said.includes("ask me before pictures"))
    return {
      tool: {
        name: "permissions.save",
        input: {
          policy: { title: "Ask before pictures", rule: "ask", scope: { tools: ["content.generate"] } },
        },
      },
    };
  if (said.includes("advert") || said.includes("ask me again"))
    return {
      tool: {
        name: "content.generate",
        input: {
          kind: "image",
          provider: "gemini_images",
          prompt: "A bright photo of marigold garlands",
          count: 1,
          confirm_cost: true,
        },
      },
    };
  return { text: "Here is a short answer." };
}

/**
 * How the job-search service grades one role for one candidate, worked out from the words alone so
 * that the same question always gets the same answer: the more of their confirmed claims' words the
 * posting uses, the better the fit. Each reason quotes the posting's "You will ..." sentence.
 */
function grade(said: string): string {
  const text = (JSON.parse(said) as { content?: unknown }).content;
  const all = typeof text === "string" ? text : JSON.stringify(text ?? "");
  const words = (s: string) => new Set(s.toLowerCase().match(/[a-z]{5,}/g) ?? []);
  const claims = [...all.matchAll(/\[(evd_[A-Za-z0-9_]+)\] ([^\n\\]+)/g)].map((m) => ({
    id: m[1] as string,
    text: m[2] as string,
  }));
  const posting = all.slice(all.lastIndexOf("job posting"));
  const quote = /You will [^.]+/.exec(posting)?.[0] ?? "";
  const seen = words(posting);
  const hits = claims.filter((c) => [...words(c.text)].some((w) => seen.has(w)));
  const n = new Set(hits.flatMap((c) => [...words(c.text)].filter((w) => seen.has(w)))).size;
  const level = n >= 3 ? "strong" : n === 2 ? "good" : n === 1 ? "stretch" : "no";
  const summary = {
    strong: "Your confirmed work matches what this role asks for.",
    good: "Most of what this role asks for is in your confirmed work.",
    stretch: "Possible, but one thing it asks for is not in your confirmed work.",
    no: "This role asks for work you have not done.",
  }[level];
  return JSON.stringify({
    grade: level,
    summary,
    reasons: quote
      ? hits.slice(0, 2).map((c) => ({ says: c.text, posting_quote: quote, evidence_ids: [c.id] }))
      : [],
    gaps: level === "strong" ? [] : ["The posting asks for experience your confirmed claims do not show."],
  });
}

/** A small campaign plan: two picture posts from the first library picture, and a storyboard. */
const CAMPAIGN = {
  concept: "Walk through the home before you visit it.",
  key_messages: ["820 sq ft carpet in Baner", "Open house on Sunday"],
  hooks: ["Morning light in every room"],
  storyboard: [
    {
      description: "The living room in morning light",
      text: "Two rooms near Baner hill",
      asset_index: 0,
      seconds: 3,
    },
    { description: "The kitchen, close", seconds: 2 },
    { description: "The open house date", text: "Sunday, 11 to 5", seconds: 3 },
    { description: "Call to visit", text: "Call to visit", seconds: 2 },
  ],
  pieces: [
    {
      title: "Announce the open house",
      kind: "image",
      channel: "instagram",
      template: "photo_headline",
      headline: "Open house this Sunday",
      subline: "2 BHK, 820 sq ft carpet, Baner",
      cta: "Call to visit",
      asset_index: 0,
      day: 0,
      post_text: "Come and see it on Sunday.",
    },
    {
      title: "The day before",
      kind: "image",
      channel: "whatsapp",
      template: "photo_headline",
      headline: "Tomorrow, 11 to 5",
      asset_index: 0,
      day: 1,
    },
  ],
};

/** Interview preparation from the same claims and posting, quoting the posting exactly. */
function prep(said: string): string {
  const g = JSON.parse(grade(said)) as {
    reasons: { says: string; posting_quote: string; evidence_ids: string[] }[];
  };
  return JSON.stringify({
    strengths: g.reasons.map((r) => ({ ...r, says: `Talk about how you ${r.says.toLowerCase()}.` })),
    topics: g.reasons.slice(0, 1).map((r) => r.posting_quote),
  });
}

export class StandInAi {
  private server: Server | null = null;
  /** Every key it was shown, so a test can prove that none went elsewhere. */
  seen: string[] = [];
  /** The existing key can run out of credit after setup. */
  outOfCredit = false;
  /** The models it lists. */
  models = ["small-test-1"];
  /** Listed, but refused when asked for, as OpenAI does for a model the account may not use. */
  refused: string[] = [];
  /** Longer turns, written by a test that needs them. */
  turns: Turn[] = [];
  /** Every request, when a test asks to keep them. */
  asked: Body[] | null = null;
  constructor(public port: number) {}
  get url() {
    return `http://127.0.0.1:${this.port}/v1`;
  }
  async start() {
    const server = createServer((q, r) => void this.handle(q, r));
    this.port = await listenLocal(server, this.port);
    this.server = server;
  }
  /** Gone at once, also in the middle of a sentence. */
  async stop() {
    const { server } = this;
    this.server = null;
    server?.closeAllConnections();
    await new Promise<void>((done) => (server ? server.close(() => done()) : done()));
  }

  private async handle(q: IncomingMessage, r: ServerResponse) {
    const say = (status: number, body: object) => {
      r.writeHead(status, { "content-type": "application/json" });
      r.end(JSON.stringify(body));
    };
    let text = "";
    for await (const d of q) text += String(d);
    const key = (q.headers.authorization ?? "").replace("Bearer ", "");
    this.seen.push(key);
    if (key !== KEYS.good && key !== KEYS.noCredit)
      return say(401, { error: { message: "Incorrect API key provided.", code: "invalid_api_key" } });
    if (q.url?.endsWith("/models"))
      return say(200, {
        object: "list",
        data: this.models.map((id) => ({ id, object: "model" })),
      });
    if (!q.url?.endsWith("/responses")) return say(404, { error: { message: "Not here" } });
    if (key === KEYS.noCredit || this.outOfCredit)
      return say(429, {
        error: {
          message: "You exceeded your current quota.",
          type: "insufficient_quota",
          code: "insufficient_quota",
        },
      });
    const body = JSON.parse(text) as Body;
    if (this.refused.includes(body.model))
      return say(404, {
        error: {
          message: `The model \`${body.model}\` does not exist or you do not have access to it.`,
          type: "invalid_request_error",
          code: "model_not_found",
        },
      });
    await this.stream(body, r);
  }

  private async stream(body: Body, r: ServerResponse) {
    this.asked?.push(body);
    const disconnected = new AbortController();
    r.once("close", () => {
      if (!r.writableFinished) disconnected.abort();
    });
    const answer = (await step(body, this.turns, disconnected.signal)) ?? reply(body);
    if (r.destroyed) return;
    r.writeHead(200, { "content-type": "text/event-stream" });
    const send = (type: string, more: object) =>
      r.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...more })}\n\n`);
    send("response.created", { response: { id: "r1", model: body.model } });
    if (answer.tool) {
      // A script can allow only one tool. In that case it is offered directly,
      // with its own arguments and no tools.call wrapper.
      const router = body.tools?.find((x) => x.name?.endsWith("tools__call"));
      const directName = answer.tool.name.replaceAll(".", "__");
      const call = router ?? body.tools?.find((x) => x.name === directName);
      if (!call) throw new Error(`No way to call a tool among ${body.tools?.map((x) => x.name).join(", ")}`);
      const item = {
        type: "function_call",
        call_id: `c${Array.isArray(body.input) ? body.input.length : 1}`,
        name: call.name,
        arguments: JSON.stringify(router ? answer.tool : answer.tool.input),
      };
      send("response.output_item.done", { output_index: 0, item });
    } else {
      for (const delta of answer.text?.match(/.{1,12}/gs) ?? []) {
        if (r.destroyed) return;
        send("response.output_text.delta", { output_index: 0, delta });
        await new Promise((f) => setTimeout(f, answer.slow ? 60 : 5));
      }
      const content = [{ type: "output_text", text: answer.text }];
      send("response.output_item.done", {
        output_index: 0,
        item: { type: "message", role: "assistant", content },
      });
    }
    const usage = { input_tokens: 20, output_tokens: 10 };
    send("response.completed", { response: { id: "r1", model: body.model, status: "completed", usage } });
    r.end();
  }
}
