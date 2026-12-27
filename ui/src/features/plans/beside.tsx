/**
 * In a conversation where somebody is finding their work: what we know, the ways to earn and the plan,
 * each one tap away once there is something in it.
 */
import { Signpost } from "lucide-react";
import { useHas, useOp } from "@/engine";
import { useOpenTranscript } from "@/features/chat/live";
import { t } from "@/i18n";
import { Button, IconButton, Menu } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useNarrow } from "@/shell/layout";

export function Beside({ conversation }: { conversation: string }) {
  const here = useHas("plans.list");
  const ways = useOp("options.list", { conversation_id: conversation }, { topics: ["plans"], enabled: here });
  const plans = useOp("plans.list", {}, { enabled: here });
  const facts = useOp("profile.get", {}, { topics: ["plans", "profile"], enabled: here });
  const narrow = useNarrow();
  const plan = plans.data?.find((p) => p.conversation_id === conversation);
  // A CV can be the only source before the owner answers a follow-up. Match
  // the file itself, never a shared filename or a document in a different chat.
  const { messages } = useOpenTranscript(conversation);
  const documents = new Set<string>();
  for (const { origin } of facts.data?.facts ?? []) {
    if (origin.kind === "document" && origin.file_id) documents.add(origin.file_id);
  }
  const about =
    facts.data?.facts.some((f) => f.origin.kind === "message" && f.origin.conversation_id === conversation) ||
    (documents.size > 0 &&
      messages.some(
        (m) =>
          m.sender.kind === "owner" && m.parts.some((p) => p.type === "file" && documents.has(p.file_id)),
      ));
  const all = [
    about && { label: t("What we know about you"), onSelect: () => openPanel("about", "me") },
    Boolean(ways.data?.length) && {
      label: t("Ways to earn"),
      onSelect: () => openPanel("ways", conversation),
    },
    plan && { label: t("Plan"), onSelect: () => openPanel("plan", plan.id) },
  ].filter((x) => x !== false && x !== undefined);
  if (all.length === 0) return null;
  if (narrow)
    return <Menu trigger={<IconButton icon={Signpost} label={t("Finding your work")} />} items={all} />;
  return (
    <>
      {all.map((x) => (
        <Button key={x.label} size="sm" onClick={x.onSelect}>
          {x.label}
        </Button>
      ))}
    </>
  );
}
