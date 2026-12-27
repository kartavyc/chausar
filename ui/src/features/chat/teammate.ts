import type { Message } from "@/contracts";
import { avatarColours } from "@/kit/avatar";
import { cleanText, passesFor } from "@/features/agents/names";

export type Proposal = { name: string; title: string; instructions: string; task: string; color: string };

// Only a complete reply may propose an agent. Never pass a parsed object to
// agents.create. Every setting beyond these display fields comes from the app.
const fields = ["name", "title", "instructions", "task", "color"];
function words(x: unknown, limit: number): x is string {
  return (
    typeof x === "string" &&
    !!x.trim() &&
    x.length <= limit &&
    !/[\p{Cc}\p{Cs}\u200b\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/u.test(x.replace(/\n/g, ""))
  );
}
export function validTeammate(p: Proposal) {
  return (
    words(p.name, 60) &&
    cleanText(p.name) === p.name.trim() &&
    !passesFor(p.name) &&
    words(p.title, 100) &&
    cleanText(p.title) === p.title.trim() &&
    words(p.instructions, 4000) &&
    words(p.task, 2000) &&
    !/^\s*\/|(?:^|\s)@/.test(p.task) &&
    avatarColours.some((c) => c.hex === p.color)
  );
}

export function teammate(message: Message, part: number, line: number, source: string): Proposal | undefined {
  if (
    source.length > 9000 ||
    message.sender.kind !== "agent" ||
    message.state !== "complete" ||
    message.parts.some((p) => p.type === "imported_turn")
  )
    return;
  const marker = /^ {0,3}(?:`{3,}|~{3,})[ \t]*teammate[ \t]*$/im;
  const text = message.parts[part];
  if (
    text?.type !== "text" ||
    message.parts.findIndex((p) => p.type === "text" && marker.test(p.text)) !== part ||
    text.text.split(/\r?\n/).findIndex((l) => marker.test(l)) !== line - 1
  )
    return;
  let v;
  try {
    v = JSON.parse(source);
  } catch {
    return;
  }
  if (
    !v ||
    typeof v !== "object" ||
    Array.isArray(v) ||
    Object.keys(v).some((k) => !fields.includes(k)) ||
    !fields.every((k) => typeof v[k] === "string")
  )
    return;
  const color = avatarColours.find((c) => c.name.toLowerCase() === v.color.toLowerCase())?.hex;
  if (!color) return;
  const draft: Proposal = {
    name: v.name.trim(),
    title: v.title.trim(),
    instructions: v.instructions.trim(),
    task: v.task.trim(),
    color,
  };
  return validTeammate(draft) ? draft : undefined;
}
