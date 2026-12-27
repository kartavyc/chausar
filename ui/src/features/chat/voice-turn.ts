import type { Agent } from "@/contracts";
import { cleanName, passesFor } from "@/features/agents/names";

type Recipient = Pick<Agent, "id" | "name" | "lead" | "state" | "hidden">;
type Turn =
  | { kind: "pause" | "resume" | "mute" | "ignore" | "incomplete" | "echo" }
  | { kind: "message"; text: string; to?: Recipient };

const normalized = (s: string) => s.normalize().trim().replace(/\s+/gu, " ");
const words = (s: string) =>
  s
    .normalize()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\p{M}]+/gu, " ")
    .trim();
export const completeSentence = (s: string) => /[.!?।॥]["')\]]*$/.test(s.trim());

/** Only final hands-free transcripts come here. No partial, typed or push-to-talk
 * input can trigger a shortcut. A longer request containing one is still a message. */
export function handsFreeTurn(transcript: string, requireName?: Recipient[], reading?: string): Turn {
  const text = transcript.trim();
  const command = normalized(text)
    .toLowerCase()
    .replace(/[.!?।॥]+$/, "")
    .trim();
  // A request to close the microphone takes precedence even over suspected echo.
  if (["mute microphone", "mute my microphone", "माइक बंद करो", "माइक बंद करें"].includes(command))
    return { kind: "mute" };
  // A loud speaker can trip the microphone even with cancellation on. If
  // these exact words were being read, leave playback paused to avoid a loop.
  const heard = words(text);
  if (!heard) return { kind: "ignore" };
  if (reading && (" " + words(reading) + " ").includes(" " + heard + " ")) return { kind: "echo" };
  switch (command) {
    case "pause reading":
    case "stop reading":
    case "पढ़ना रोको":
    case "पढ़ना रोकें":
      return { kind: "pause" };
    case "resume reading":
    case "continue reading":
    case "आगे पढ़ो":
    case "आगे पढ़ें":
      return { kind: "resume" };
  }
  if (!requireName) return { kind: "message", text };

  // Keep the address in the shared transcript. Only an explicit, unique full
  // name at the start decides who answers, never an @mention in the request.
  const rest = /^(?:hey|सुनो|हे)[,\s]+(.+)$/iu.exec(normalized(text))?.[1]?.toLowerCase();
  if (!rest) return { kind: "ignore" };
  let to: Recipient | undefined;
  let body = "";
  for (const agent of requireName) {
    const name = normalized(agent.name).toLowerCase();
    const names = agent.lead ? [name, "chausar", "चौसर"] : [name];
    const match = names.find(
      (n) => n && rest.startsWith(n) && /^(?:[,:।.!?]|\s|$)/u.test(rest.slice(n.length)),
    );
    if (!match) continue;
    // Includes overlapping names like Mira and Mira Singh without a comma.
    if (to) return { kind: "ignore" };
    to = agent;
    body = rest.slice(match.length);
  }
  if (
    !to ||
    to.hidden ||
    to.state !== "active" ||
    cleanName(to.name) !== to.name ||
    passesFor(to.name, to.lead)
  )
    return { kind: "ignore" };
  if (/^[.!?।॥]/.test(body.trim()) || !/[\p{L}\p{N}]/u.test(body) || !completeSentence(text))
    return { kind: "incomplete" };
  return { kind: "message", text, to };
}
