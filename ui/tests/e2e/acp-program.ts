/** One program for all three, told apart by its name. It writes down every start. */
export const standIn = (log: string) => `#!${process.execPath}
const fs = require("fs"), path = require("path"), net = require("net");
const name = path.basename(process.argv[1]);
const log = ${JSON.stringify(log)};
try { fs.appendFileSync(path.join(log, name + ".starts"), "started\\n"); } catch {}
const home = process.env.HOME || "";
const signed = () => name === "hermes" || fs.existsSync(path.join(log, name + ".signed")) || fs.existsSync(path.join(home, "signed"));
const say = (m) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...m }) + "\\n");
// Shut in, it asks for an address of its own on every turn after the first.
function reach(done) {
  const counted = path.join(home, "turns");
  const n = (Number(fs.existsSync(counted) ? fs.readFileSync(counted, "utf8") : 0) || 0) + 1;
  fs.writeFileSync(counted, String(n));
  const proxy = process.env.HTTPS_PROXY;
  if (name !== "gemini" || n < 2 || !proxy) return done(true);
  const u = new URL(proxy);
  const c = net.connect(Number(u.port), u.hostname, () => c.write("CONNECT api.example.test:443 HTTP/1.1\\r\\nHost: api.example.test\\r\\n\\r\\n"));
  let got = "";
  c.on("data", (d) => { got += d; if (got.includes("\\r\\n")) { c.destroy(); done(!got.startsWith("HTTP/1.1 403")); } });
  c.on("error", () => done(false));
}
const zen = name === "opencode" && fs.existsSync(path.join(log, "zen"));
let model = name === "hermes" ? "first:shared" : "opencode-go/fixture";
let buf = "", waiting = null;
process.stdin.on("data", (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf("\\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.id === undefined) continue;
    // The owner's answer to what it asked to run.
    if (!m.method) {
      if (m.id !== "ask-make" || !waiting) continue;
      const chose = (m.result && m.result.outcome && (m.result.outcome.optionId || m.result.outcome.outcome)) || "none";
      fs.writeFileSync(path.join(log, name + ".answer"), chose);
      say({ method: "session/update", params: { sessionId: "s1", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: chose === "yes" ? "Built." : "Not built." } } } });
      say({ id: waiting, result: { stopReason: "end_turn" } });
      waiting = null;
      continue;
    }
    if (name === "hermes") {
      const event = m.method === "session/prompt"
        ? JSON.stringify(m.params.prompt).includes("This is a connection test.") ? "test" : "work"
        : m.method;
      fs.appendFileSync(path.join(log, "hermes.events"), event + "\\n");
    }
    const ok = (result) => say({ id: m.id, result });
    if (m.method === "session/prompt" && JSON.stringify(m.params.prompt).includes("Please run make")) {
      waiting = m.id;
      say({ id: "ask-make", method: "session/request_permission", params: { sessionId: "s1",
        toolCall: { toolCallId: "c1", kind: "execute", title: "Run make", rawInput: { command: "make menu" } },
        options: [{ optionId: "always", name: "Always", kind: "allow_always" }, { optionId: "yes", name: "Yes", kind: "allow_once" }, { optionId: "no", name: "No", kind: "reject_once" }] } });
      continue;
    }
    if (m.method === "initialize") ok({ protocolVersion: 1, agentCapabilities: { auth: { status: {} } }, authMethods: [], agentInfo: { name, version: "0.0.1" } });
    else if (m.method === "auth/status") {
      const status = { state: signed() ? "authenticated" : "unauthenticated" };
      const signIn = path.join(log, name + ".subscription");
      if (fs.existsSync(signIn)) status._meta = { "chausar.dev/subscriptionSignIn": JSON.parse(fs.readFileSync(signIn, "utf8")) };
      ok(status);
    }
    else if (zen && m.method === "session/new") ok({ sessionId: "s1", models: {
      currentModelId: model,
      availableModels: [
        "opencode-go/fixture",
        "opencode/big-pickle",
        "opencode/beam-free",
        ...(fs.existsSync(path.join(log, "opencode.go")) ? ["opencode-go/added"] : []),
      ].map(modelId => ({ modelId, name: modelId }))
    } });
    else if (name === "hermes" && m.method === "session/new") ok({ sessionId: "s1", models: {
      currentModelId: model,
      availableModels: ["first:shared", "second:shared"].map(modelId => ({ modelId, name: "Shared" }))
    }, modes: { currentModeId: "code", availableModes: [{ id: "code", name: "Code" }, { id: "plan", name: "Plan" }] } });
    else if ((zen || name === "hermes") && m.method === "session/set_model") { model = m.params.modelId; ok({}); }
    else if (m.method === "session/new" && !signed()) say({ id: m.id, error: { code: -32000, message: "Authentication required" } });
    else if (m.method === "session/new") ok({ sessionId: "s1", modes: { currentModeId: "code", availableModes: [{ id: "code", name: "Code" }, { id: "plan", name: "Plan" }] } });
    else if (m.method === "session/prompt") reach((fine) => {
      if (name === "opencode" || name === "hermes") fs.appendFileSync(path.join(log, name + ".prompts"), model + "\\n");
      if (!fine) return say({ id: m.id, error: { code: -32603, message: "Could not reach api.example.test" } });
      say({ method: "session/update", params: { sessionId: "s1", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ready" } } } });
      ok({ stopReason: "end_turn" });
    });
    else ok({});
  }
});
process.stdin.on("end", () => process.exit(0));
`;
