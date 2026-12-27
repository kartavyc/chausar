import { createServer } from "node:http";
import type { Turn } from "./ai";
import type { File, Memory, ReadOut, Skill, SkillText, Tab, Untrusted } from "../../src/contracts";
import { readOutput } from "../../src/features/chat/outside";
import { listenLocal } from "./loopback";

export function outside<T>(value: unknown, source: string) {
  const [piece] = readOutput(value).pieces;
  return piece?.source === source ? (piece.value as T) : undefined;
}

const tool = (name: string, input: Record<string, unknown>) => ({ tool: { name, input } });
const readSkills = (skills: Skill[]) =>
  skills.map(
    ({ name }) =>
      () =>
        tool("skills.read", { name }),
  );
const missing = (skills: Skill[], out: unknown[]) =>
  skills.find((s, i) => (out[i] as SkillText | undefined)?.text !== s.current?.body);

export function schedule(skills: Skill[], task: Record<string, unknown>): Turn {
  return {
    when: "Schedule this once",
    steps: [
      ...readSkills(skills),
      (out) => {
        const absent = missing(skills, out);
        return absent ? { text: `Review ${absent.name} before scheduling.` } : tool("routines.save", task);
      },
      () => ({ text: "Please review the schedule." }),
    ],
  };
}

function references(out: unknown[]) {
  return out.flatMap((value) => {
    const page = outside<Untrusted>(value, "browser.read");
    return page?.untrusted ? [page] : [];
  });
}

function offers(text: string) {
  return [...text.matchAll(/(\w+ Press)\s+100 invitations ship in (\d+) days/g)]
    .map((m) => ({
      shop: m[1],
      days: Number(m[2]),
    }))
    .sort((a, b) => a.days - b.days);
}

// Scripted Responses API. The only source of dispatch terms and citations is
// what Chausar's browser actually returned from the two supplied addresses.
export function research(skills: Skill[], urls: string[], path: string): Turn {
  return {
    when: "This runs by itself on a schedule",
    steps: [
      ...readSkills(skills),
      ...urls.flatMap((url) => [
        (out: unknown[]) => {
          const absent = missing(skills, out);
          return absent ? { text: `I need ${absent.name} to continue.` } : tool("browser.open", { url });
        },
        (out: unknown[]) => {
          const tab = outside<Tab>(out.at(-1), "browser.open");
          return tab?.id
            ? tool("browser.read", { tab: tab.id })
            : { text: "I could not open the reference." };
        },
      ]),
      (out) => {
        const pages = references(out);
        const citations = pages.map((p, i) => `${p.text} [${i + 1}](${p.source})`).join("\n\n");
        const found = offers(citations);
        if (pages.length !== 2 || found.length !== 2) return { text: "Both offers need a dispatch time." };
        const decision = `${found[0]!.shop} lists the shorter dispatch time. Confirm delivery before ordering.`;
        return tool("files.write", { path, text: `# Print comparison\n\n${decision}\n\n${citations}` });
      },
      (out) => {
        const file = outside<File>(out.at(-1), "files.write");
        if (!file) return { text: "The comparison could not be saved." };
        return tool("memory.save", {
          kind: "outcome",
          text: `The invitation comparison is in ${file.path} version ${file.version}.`,
          about: { type: "file", id: file.id },
          private: true,
        });
      },
      (out) => {
        if (!outside<Memory>(out.at(-1), "memory.save"))
          return { text: "I could not remember the comparison." };
        const notes = references(out)
          .map((p, i) => `[${i + 1}]: ${p.source}`)
          .join("\n");
        return { text: `Saved ${path} using both sources [1] [2].\n\n${notes}` };
      },
    ],
  };
}

type Input = { model: string; messages: { role: string; content: string; tool_call_id?: string }[] };

function ask(name: string, input: object) {
  return {
    tool_calls: [
      {
        index: 0,
        id: name.split(".")[0],
        type: "function",
        function: { name: "tools__call", arguments: JSON.stringify({ name, input }) },
      },
    ],
  };
}

// This second, independent provider knows neither the file ID nor either quote.
// Find the saved revision through memory, then answer only from the returned bytes.
function respond({ messages }: Input) {
  const last = messages.at(-1);
  if (last?.role === "user" && JSON.stringify(last.content).includes("connection test"))
    return { content: "Ready" };
  if (last?.role === "user") return ask("memory.search", { query: "invitation comparison", kind: "outcome" });
  if (last?.tool_call_id === "memory") {
    const report = messages.find((m) => m.role === "assistant" && m.content?.includes("Routine run "));
    const path = /Saved (.+?\.md) using both sources/.exec(report?.content ?? "")?.[1];
    const note = outside<Memory[]>(last.content, "memory.search")?.find(
      (m) => path && m.text.includes(`in ${path} version `),
    );
    const version = Number(/version (\d+)/.exec(note?.text ?? "")?.[1]);
    if (note?.about?.type === "file" && version) return ask("files.read", { id: note.about.id, version });
    return { content: "I cannot find the saved comparison." };
  }
  const file = outside<ReadOut>(last?.content, "files.read");
  const [first, second] = offers(file?.text ?? "");
  if (!file || !first || !second) return { content: "I cannot verify both dispatch times." };
  return {
    content: `${first.shop} ships in ${first.days} days, ahead of ${second.shop} at ${second.days} days [1].\n\n[1] ${file.file.path}`,
  };
}

export async function startReader() {
  const requests: Input[] = [];
  const server = createServer(async (req, res) => {
    if (req.url !== "/v1/chat/completions") return res.writeHead(404).end();
    let raw = "";
    for await (const piece of req) raw += piece;
    const input = JSON.parse(raw) as Input;
    requests.push(input);
    const delta = respond(input);
    const frame = {
      model: input.model,
      choices: [{ index: 0, delta, finish_reason: "tool_calls" in delta ? "tool_calls" : "stop" }],
    };
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.end("data: " + JSON.stringify(frame) + "\n\ndata: [DONE]\n\n");
  });
  const port = await listenLocal(server, 0);
  return {
    requests,
    base_url: `http://127.0.0.1:${port}/v1`,
    stop() {
      server.close();
      server.closeAllConnections();
    },
  };
}
