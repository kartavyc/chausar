import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export const income = {
  request: "How could I earn more? Please look at my CV.",
  initial: "Check what similar roles pay",
  correction: "I am keeping my job. International freelance work only. Show me a plan first.",
  revised: "Plan a weekend project for an overseas client",
  plan: "Keep your job. You built valuation models for eight acquisitions. We could offer an overseas founder a weekend review of one model or a short coaching call. Which would you like to draft?",
  choice: "Draft the weekend review for a founder in Canada. Save it here. Do not send it.",
  path: "Offer.txt",
  offer:
    "Weekend valuation review for a Canadian founder\n\nI have built valuation models for eight acquisitions. Share one model and I will review the assumptions and return a one-page list of risks by Sunday.",
  saved: "I saved Offer.txt for your review. Nothing was sent.",
};

// Scripted advice tests handoff and persistence, not independent model judgment.
// Capture the inputs at the provider end of the wire, never
// the thread configuration (which contains the run's MCP credentials).
export function installIncomeCodex(home: string, listings: string) {
  const log = join(home, "inputs.jsonl");
  writeFileSync(log, "");
  const program =
    `#!${process.execPath}
const scenario = ${JSON.stringify({ ...income, listings, log, context: join(home, "context") })};
` +
    String.raw`
const fs = require("node:fs");
const input = require("node:readline").createInterface({ input: process.stdin });
const say = m => process.stdout.write(JSON.stringify(m) + "\n");
const record = entry => fs.appendFileSync(scenario.log, JSON.stringify(entry) + "\n");
let mcp, threadId, turnId, corrected = false, serial = 0;
const note = (method, params) => say({ method, params: { threadId, turnId, ...params } });
const plan = step => note("turn/plan/updated", { plan: [{ step, status: "inProgress" }] });

async function call(tool, args) {
  if (!mcp?.url.startsWith("http://127.0.0.1:")) throw Error("Expected local MCP");
  const id = ++serial;
  const item = { id: "call-" + id, type: "mcpToolCall", server: "chausar", tool, arguments: args };
  note("item/started", { item: { ...item, status: "inProgress" } });
  const response = await fetch(mcp.url, {
    method: "POST", redirect: "error",
    headers: { ...mcp.http_headers, "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id, method: "tools/call", params: { name: tool, arguments: args } })
  });
  const { result } = await response.json();
  if (!result || result.isError) throw Error("Failed " + tool);
  note("item/completed", { item: { ...item, status: "completed", result } });
  return result.content[0].text;
}
const browse = (name, input) => call("tools_call", { name, input });

async function answer(text) {
  if (text.includes(scenario.choice)) {
    if (fs.readFileSync(scenario.context, "utf8") !== threadId) throw Error("Missing corrected thread");
    const saved = await call("files_write", { path: scenario.path, text: scenario.offer, attach_to_reply: true });
    if (!saved.includes(scenario.path)) throw Error("Missing draft");
    return scenario.saved;
  }
  if (!text.includes(scenario.request)) throw Error("Unexpected turn");
  const commands = [...text.matchAll(/\b(documents_text) (\{"file_id":"file_[0-9a-f]{32}"\})/g)];
  if (commands.length !== 1) throw Error("Missing or ambiguous CV");
  const [, tool, args] = commands[0];
  const cv = await call(tool, JSON.parse(args));
  if (!cv.includes("valuation models for eight acquisitions")) throw Error("CV text missing");
  plan(scenario.initial);
  const opened = await browse("browser.open", { url: scenario.listings });
  const tab = opened.match(/"id":\s*"(tab_\w+)"/)?.[1];
  if (!tab) throw Error("No research tab");
  const snapshot = await browse("browser.snapshot", { tab });
  const ref = snapshot.match(/Finance analyst · Salary [^\[]+\[(e\d+)\]/)?.[1];
  if (!ref) throw Error("Missing salary link");
  const result = await browse("browser.click", { tab, ref });
  if (!result.includes("read-only") || !corrected) throw Error("Missing read or correction");
  fs.writeFileSync(scenario.context, threadId);
  return scenario.plan;
}

function finish(text) {
  const item = { type: "agentMessage", id: "reply-" + turnId, text, phase: "final_answer" };
  note("item/agentMessage/delta", { itemId: item.id, delta: text });
  note("item/completed", { item });
  note("turn/completed", { turn: { id: turnId, status: "completed", error: null } });
}

input.on("line", line => {
  if (!line.trim()) return;
  const m = JSON.parse(line);
  if (m.id === undefined) return;
  const ok = result => say({ id: m.id, result });
  const p = m.params ?? {};
  switch (m.method) {
    case "initialize": return ok({ userAgent: "chausar/0.178.0 (Mac OS)" });
    case "config/read": return ok({ config: { cli_auth_credentials_store: "file" } });
    case "account/read": return ok({ account: { type: "chatgpt", email: "ira@example.test", planType: "plus" }, requiresOpenaiAuth: true });
    case "model/list": return ok({ data: [{ id: "local-model", model: "local-model", displayName: "Local model", isDefault: true, hidden: false, supportedReasoningEfforts: [], defaultReasoningEffort: "medium", inputModalities: ["text"] }], nextCursor: null });
    case "thread/start":
    case "thread/resume":
      threadId = p.threadId ?? require("node:crypto").randomUUID();
      mcp = p.config?.mcp_servers?.chausar;
      return ok({ thread: { id: threadId }, model: "local-model", activePermissionProfile: { id: p.config?.default_permissions || "chausar" } });
    case "turn/start": {
      corrected = false;
      turnId = require("node:crypto").randomUUID();
      const text = p.input.map(x => x.text ?? "").join("\n");
      ok({ turn: { id: turnId, status: "inProgress" } });
      if (text === "This is a connection test. Reply with the single word: ready") return finish("ready");
      record({ method: m.method, threadId: p.threadId, turnId, text });
      // Keep consuming RPCs while Chausar is waiting for the local page.
      answer(text).then(finish, error => finish(error.message));
      return;
    }
    case "turn/steer":
      record({ method: m.method, threadId: p.threadId, expectedTurnId: p.expectedTurnId, input: p.input });
      if (p.threadId !== threadId || p.expectedTurnId !== turnId || p.input[0]?.text !== scenario.correction)
        return say({ id: m.id, error: { code: -32000, message: "Unexpected correction" } });
      corrected = true;
      ok({ turnId });
      return plan(scenario.revised);
    case "thread/unsubscribe": return ok({ status: "unsubscribed" });
    default: return ok({});
  }
});
`;
  writeFileSync(join(home, "codex"), program, { mode: 0o755 });
  return () =>
    readFileSync(log, "utf8")
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line));
}
