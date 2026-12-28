// Local ACP stand-in. It never runs a command. Its journal records exactly what crossed stdio.
const { randomUUID } = require("node:crypto");
const { appendFileSync } = require("node:fs");
const { join } = require("node:path");
const { createInterface } = require("node:readline");

let cwd;
let session;
let promptId;
let freshRequest;
const say = (message) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n");
const reply = (id, result) => say({ id, result });
const record = (entry) =>
  appendFileSync(join(cwd, "permission-recovery.jsonl"), JSON.stringify({ session, ...entry }) + "\n");
const update = (text) =>
  say({
    method: "session/update",
    params: {
      sessionId: session,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text } },
    },
  });
const finish = (text) => {
  update(text);
  reply(promptId, { stopReason: "end_turn" });
  promptId = undefined;
};
const ask = (id) => {
  record({ kind: "request", id });
  say({
    id,
    method: "session/request_permission",
    params: {
      sessionId: session,
      toolCall: {
        toolCallId: "same-tool-call",
        kind: "execute",
        title: "Print a sample marker",
        rawInput: { command: "echo synthetic-acp-permission" },
      },
      options: [
        { optionId: "yes", kind: "allow_once", name: "Allow once" },
        { optionId: "no", kind: "reject_once", name: "Decline" },
      ],
    },
  });
};

createInterface({ input: process.stdin }).on("line", (line) => {
  const { id, method, params, result } = JSON.parse(line);
  switch (method) {
    case "initialize":
      reply(id, { protocolVersion: 1, agentCapabilities: { loadSession: true } });
      break;
    case "session/new":
      cwd = params.cwd;
      session = randomUUID();
      reply(id, {
        sessionId: session,
        modes: { currentModeId: "plan", availableModes: [{ id: "plan", name: "Plan" }] },
      });
      break;
    case "session/load":
      cwd = params.cwd;
      session = params.sessionId;
      record({ kind: "load" });
      reply(id, {});
      break;
    case "session/set_mode":
      reply(id, {});
      break;
    case "session/prompt": {
      promptId = id;
      const text = params.prompt.filter((block) => block.type === "text").map((block) => block.text);
      const history = text.filter((block) => block.startsWith("This conversation continues an earlier one."));
      const input = text.filter((block) => !block.startsWith("<instructions>\n") && !history.includes(block));
      if (
        input.some((block) => block.includes("This is a connection test. Reply with the single word: ready"))
      ) {
        finish("ready");
        break;
      }
      record({ kind: "prompt", input, history });
      if (input.some((block) => block.includes("Summarize the sample check only."))) {
        finish("The sample check is recorded.");
      } else if (input.some((block) => block.includes("Ask again for the cancelled sample permission."))) {
        freshRequest = `fresh-${session}`;
        ask(freshRequest);
      } else if (input.some((block) => block.includes("Request the sample command twice."))) {
        update("Two sample requests are ready.");
        ask("original-a");
        ask("original-b");
        // Leave the turn open so the engine can be interrupted with one answer still pending.
      } else {
        throw Error("Unexpected fixture prompt");
      }
      break;
    }
    case "session/cancel":
      record({ kind: "cancel" });
      if (promptId !== undefined) reply(promptId, { stopReason: "cancelled" });
      promptId = undefined;
      break;
    case undefined: {
      const outcome = result?.outcome;
      record({ kind: "answer", id, outcome });
      if (outcome?.optionId === "yes") record({ kind: "acted", id });
      if (id === freshRequest) finish("The new sample permission was answered.");
      break;
    }
    default:
      throw Error(`Unexpected fixture method ${method}`);
  }
});
