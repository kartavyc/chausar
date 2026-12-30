// Only protocol traffic on stdio. Count prompts without storing their contents.
const { appendFileSync } = require("node:fs");
const { basename, join } = require("node:path");
const { createInterface } = require("node:readline");
const name = basename(process.argv[1]);
const sessionId = "a71f5501-4a32-4fb8-aeb3-f7ccf8199331";
const send = (value) => process.stdout.write(JSON.stringify(value) + "\n");
const answer = "The small box costs ₹340.";
// Confined ACP programs can write only inside their own home.
const logDir = name.endsWith("-acp") ? process.env.HOME : __dirname;
const count = () => appendFileSync(join(logDir, "requests"), "x");

if (name === "claude" && process.argv.includes("--version")) {
  console.log("2.1.300");
  process.exit(0);
}
if (name === "claude" && process.argv[2] === "auth") {
  send({ loggedIn: true, email: "sample@example.test" });
  process.exit(0);
}

createInterface({ input: process.stdin }).on("line", (line) => {
  const { id, method, params } = JSON.parse(line);
  if (name === "claude") {
    count();
    send({ type: "system", subtype: "init", session_id: sessionId, model: "sample" });
    send({ type: "assistant", message: { content: [{ type: "text", text: answer }] } });
    send({ type: "result", subtype: "success", is_error: false, session_id: sessionId, result: answer });
    return;
  }
  if (id === undefined) return;
  if (name === "codex") {
    const ok = (result) => send({ id, result });
    if (method === "initialize") return ok({ userAgent: "chausar/fictional" });
    if (method === "config/read") return ok({ config: { cli_auth_credentials_store: "file" } });
    if (method === "account/read")
      return ok({
        account: { type: "chatgpt", email: "sample@example.test", planType: "plus" },
        requiresOpenaiAuth: true,
      });
    if (method === "model/list") return ok({ data: [{ id: "sample", model: "sample", isDefault: true }] });
    if (method === "thread/start")
      return ok({
        thread: { id: sessionId },
        model: "sample",
        activePermissionProfile: { id: params.config.default_permissions },
      });
    if (method === "turn/start") {
      count();
      ok({ turn: { id: "one", status: "inProgress" } });
      send({
        method: "turn/completed",
        params: {
          threadId: sessionId,
          turn: {
            id: "one",
            status: "completed",
            items: [{ id: "reply", type: "agentMessage", text: answer }],
          },
        },
      });
      return;
    }
    return ok({});
  }
  const ok = (result) => send({ jsonrpc: "2.0", id, result });
  if (method === "initialize")
    return ok({ protocolVersion: 1, agentInfo: { name, version: "1.0" }, agentCapabilities: {} });
  if (method === "session/new")
    return ok({
      sessionId,
      modes: { currentModeId: "plan", availableModes: [{ id: "plan", name: "Plan" }] },
    });
  if (method === "session/prompt") {
    count();
    send({
      jsonrpc: "2.0",
      method: "session/update",
      params: {
        sessionId,
        update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: answer } },
      },
    });
    return ok({ stopReason: "end_turn" });
  }
  ok({});
});
