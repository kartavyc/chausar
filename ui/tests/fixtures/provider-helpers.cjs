// Local stdio programs. The test advances the stream only after checking the UI.
// The named child tools are protocol observations and never execute.
const { existsSync } = require("node:fs");
const { basename, join } = require("node:path");
const { createInterface } = require("node:readline");
const { setTimeout: delay } = require("node:timers/promises");
const name = basename(process.argv[1]);
const claude = name === "claude";
const send = (value) => process.stdout.write(JSON.stringify(value) + "\n");
const sessionId = "a71f5501-4a32-4fb8-aeb3-f7ccf8199331";
const hidden = "orchid-private-";
const first = hidden + "first";
const second = hidden + "second";
const rpc = (message) => send({ jsonrpc: "2.0", ...message });
const update = (update) => rpc({ method: "session/update", params: { sessionId, update } });
const assistant = (content, parent_tool_use_id) =>
  send({ type: "assistant", message: { content }, parent_tool_use_id });
const text = (text) => ({ type: "text", text });

if (claude && process.argv.includes("--version")) {
  console.log("2.1.300");
  process.exit(0);
}
if (claude && process.argv[2] === "auth") {
  send({ loggedIn: true, email: "sample@example.test" });
  process.exit(0);
}

const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
async function receive() {
  const line = await lines.next();
  if (line.done) process.exit(0);
  return JSON.parse(line.value);
}

async function start(id) {
  const input = { subagent_type: "explore", prompt: hidden + "prompt" };
  if (claude) {
    if (id === second) await gate("pair");
    assistant([{ type: "tool_use", name: "Agent", id, input }]);
    return;
  }
  const toolCall = {
    sessionUpdate: "tool_call",
    toolCallId: id,
    title: "subagent",
    kind: "other",
    status: "pending",
    rawInput: { agent: "explore" },
  };
  update(toolCall);
  rpc({
    id,
    method: "session/request_permission",
    params: {
      sessionId,
      toolCall,
      options: [
        { optionId: "yes", kind: "allow_once", name: "Allow once" },
        { optionId: "no", kind: "reject_once", name: "Decline" },
      ],
    },
  });
  const answer = await receive();
  if (answer.id !== id || answer.result.outcome.optionId !== "yes") throw Error("Permission not delivered");
  if (id === second) await gate("pair");
  // Permission reviews have their own disclosure rules. Only the ensuing
  // provider updates include the child's private instructions.
  update({ sessionUpdate: "tool_call_update", toolCallId: id, rawInput: input, status: "in_progress" });
}

function action(parent, id, kind) {
  const input = { path: hidden + "file" };
  if (claude) {
    const name = { read: "Read", search: "Grep", execute: "Bash" }[kind];
    assistant([text(hidden + "notes"), { type: "tool_use", name, id, input }], parent);
  } else {
    update({
      sessionUpdate: "agent_message_chunk",
      parentToolCallId: parent,
      content: text(hidden + "notes"),
    });
    update({
      sessionUpdate: "tool_call",
      parentToolCallId: parent,
      toolCallId: id,
      kind,
      title: hidden + "title",
      rawInput: input,
      status: "in_progress",
    });
  }
}

function result(id, failed) {
  const content = hidden + "result";
  if (claude)
    send({
      type: "user",
      message: { content: [{ type: "tool_result", tool_use_id: id, content, is_error: failed }] },
    });
  else
    update({
      sessionUpdate: "tool_call_update",
      toolCallId: id,
      status: failed ? "failed" : "completed",
      rawOutput: content,
    });
}

async function gate(stage) {
  while (!existsSync(join(__dirname, stage))) {
    if (!existsSync(__dirname) || process.stdin.readableEnded) process.exit(0);
    await delay(20);
  }
}

async function work() {
  await start(first);
  await start(second);
  await gate("actions");
  // Call ids may repeat across helpers. A replay within one helper counts once.
  action(first, "shared", "search");
  action(second, "shared", "execute");
  action(first, "shared", "search");
  await gate("more");
  action(first, "another", "read");
  await gate("failure");
  result(first, true);
  action(first, "late", "execute");
  await gate("success");
  result(second, false);
  await gate("finish");
}

async function main() {
  for (;;) {
    const message = await receive();
    const reply = (result) => rpc({ id: message.id, result });
    if (claude) send({ type: "system", subtype: "init", session_id: sessionId });
    else if (message.method === "initialize") {
      reply({ protocolVersion: 1, agentInfo: { name, version: "1.0" }, agentCapabilities: {} });
      continue;
    } else if (message.method === "session/new") {
      reply({ sessionId, modes: { currentModeId: "plan", availableModes: [{ id: "plan", name: "Plan" }] } });
      continue;
    } else if (message.method !== "session/prompt") {
      reply({});
      continue;
    }
    const checking = JSON.stringify(message).includes("This is a connection test.");
    if (!checking) await work();
    const answer = checking ? "ready" : "The sample review is complete.";
    if (claude) {
      assistant([text(answer)]);
      send({ type: "result", subtype: "success", is_error: false, session_id: sessionId, result: answer });
      return;
    }
    update({ sessionUpdate: "agent_message_chunk", content: text(answer) });
    reply({ stopReason: "end_turn" });
  }
}
void main();
