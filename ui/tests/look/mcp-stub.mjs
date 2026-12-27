// A tiny tool server that speaks MCP over standard input, for the pictures. It offers three
// invented tools and does nothing else; nothing leaves this computer.
import { createInterface } from "node:readline";
const tools = [
  {
    name: "search_notes",
    description: "Search the studio's notes for a word.",
    inputSchema: { type: "object" },
    annotations: { readOnlyHint: true },
  },
  { name: "add_note", description: "Add a note to the studio's notebook.", inputSchema: { type: "object" } },
  { name: "email_notes", description: "Email the notebook to a colleague.", inputSchema: { type: "object" } },
];
const reply = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
createInterface({ input: process.stdin }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.method === "initialize")
    reply(m.id, {
      protocolVersion: m.params?.protocolVersion ?? "2025-03-26",
      capabilities: { tools: {} },
      serverInfo: { name: "notes", version: "1" },
    });
  else if (m.method === "tools/list") reply(m.id, { tools });
  else if (m.id !== undefined) reply(m.id, {});
});
