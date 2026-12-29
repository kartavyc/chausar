import type { Shown } from "@/contracts";
import { ShownList } from "@/features/approvals/shown";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

const engineLines = new Set([
  "Last worked",
  "Provider history",
  "Removed",
  "Review",
  "Stays",
  "Stops with it",
  "Temporary folders",
  "Temporary AI folders",
]);

function localize(line: Shown): Shown {
  // Chat titles and names are data. Translate only sentences written by the engine.
  if (line.written || line.display) return line;
  if (line.label === "Gone for good") return { ...line, label: t("Gone for good"), text: said(line.text) };
  if (line.label === "Provider sessions") {
    const [, name, total, shared] = /^(.*) · (\d+) · (\d+) shared$/s.exec(line.text) ?? [];
    if (name && total && shared)
      return { ...line, text: name + "\n" + t("{total} sessions · {shared} shared", { total, shared }) };
  }
  if (line.label === "Goes") {
    const [, title, messages] = /^(.*), (\d+) messages, everything said in it$/s.exec(line.text) ?? [];
    if (title !== undefined && messages !== undefined) {
      return { ...line, text: title + "\n" + t("{n} messages in this chat", { n: messages }) };
    }
    const memories = /^What only it remembered, (\d+) memories$/.exec(line.text)?.[1];
    if (memories) return { ...line, text: t("{n} private memories", { n: memories }) };
    if (line.text === "Agent picture") return { ...line, text: t("Agent picture") };
    const copies = "Memory service copies, ";
    if (line.text.startsWith(copies)) {
      return { ...line, text: t("Memory service copies") + "\n" + line.text.slice(copies.length) };
    }
  }
  return engineLines.has(line.label) ? { ...line, text: said(line.text) } : line;
}

export function AgentRemovalReview({ shown, all }: { shown: Shown[]; all?: boolean }) {
  return <ShownList shown={shown.map(localize)} all={all} />;
}
