/** Codex's app server, signed out, as an empty folder of its own leaves it. It writes down its folder. */
export const codexStandIn = (log: string) => `#!${process.execPath}
const fs = require("fs"), path = require("path");
const folder = process.env.CODEX_HOME;
const id = path.basename(path.dirname(folder));
const file = suffix => path.join(${JSON.stringify(log)}, id + "." + suffix);
fs.writeFileSync(file("home"), folder);
const settings = () => fs.existsSync(file("json")) ? JSON.parse(fs.readFileSync(file("json"), "utf8")) : {};
let look;
const say = (m) => process.stdout.write(JSON.stringify(m) + "\\n");
const signed = () => fs.existsSync(file("signed"));
let buf = "";
process.stdin.on("data", (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf("\\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.id === undefined) continue;
    const ok = (result) => say({ id: m.id, result });
    if (m.method === "initialize") ok({ userAgent: "chausar/0.178.0 (Mac OS)" });
    else if (m.method === "config/read") ok({ config: { cli_auth_credentials_store: "file" } });
    else if (m.method === "account/read")
      ok({ account: signed() ? { type: "chatgpt", email: settings().email ?? "asha@example.com", planType: "plus" } : null, requiresOpenaiAuth: true });
    else if (m.method === "account/login/start") {
      fs.appendFileSync(file("starts"), "x");
      const start = () => ok({ type: "chatgpt", loginId: "l1", authUrl: "https://auth.openai.com/oauth/authorize?test=1" });
      if (fs.existsSync(file("hold"))) {
        const held = setInterval(() => {
          if (fs.existsSync(file("hold"))) return;
          clearInterval(held);
          start();
        }, 50);
      } else start();
      look = setInterval(() => {
        if (!signed()) return;
        clearInterval(look);
        say({ method: "account/login/completed", params: { loginId: "l1", success: true } });
        say({ method: "account/updated", params: { authMode: "chatgpt" } });
      }, 100);
    }
    else if (m.method === "account/login/cancel") {
      clearInterval(look);
      fs.appendFileSync(file("cancelled"), "x");
      ok({ status: "canceled" });
    }
    else if (m.method === "account/rateLimits/read") {
      fs.appendFileSync(file("limit-reads"), "x");
      if (settings().rateLimits) {
        ok({ rateLimits: settings().rateLimits });
        continue;
      }
      const usedPercent = settings().used;
      ok({ rateLimits: usedPercent == null ? {} : { primary: { usedPercent, windowDurationMins: 300, resetsAt: Math.floor(Date.now()/1000)+3600 } } });
    }
    else if (m.method === "model/list")
      ok({ data: signed() ? ["m1", ...(settings().models ?? [])].map((id, i) => ({ id, model: id, displayName: id.toUpperCase(), isDefault: i === 0, hidden: false, supportedReasoningEfforts: [], defaultReasoningEffort: "medium", inputModalities: ["text"] })) : [], nextCursor: null });
    else if (m.method === "thread/start") ok({ thread: { id: "t1" }, model: "m1", activePermissionProfile: { id: "chausar" } });
    else if (m.method === "turn/start") {
      fs.appendFileSync(file("asked"), "x");
      ok({ turn: { id: "u1", status: "inProgress" } });
      const note = (method, params) => say({ method, params: { threadId: "t1", turnId: "u1", ...params } });
      note("item/agentMessage/delta", { itemId: "i1", delta: "OK" });
      note("item/completed", { item: { type: "agentMessage", id: "i1", text: "OK", phase: null } });
      note("turn/completed", { turn: { id: "u1", status: "completed", error: null } });
    }
    else ok({});
  }
});
process.stdin.on("end", () => process.exit(0));
`;
