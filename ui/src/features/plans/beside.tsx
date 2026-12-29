/** Only records belonging to this conversation can offer a way into its work.
 * Opening one is a deliberate navigation. The panel route owns restoration. */
import { ClipboardList, Contact, Signpost, type LucideIcon } from "lucide-react";
import { useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import { useOpenTranscript } from "@/features/chat/live";
import { t } from "@/i18n";
import { Button, IconButton, Menu } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useNarrow } from "@/shell/layout";
import { useCan } from "@/shell/role";

function entry(kind: string, id: string, label: string, icon: LucideIcon) {
  return { label, icon, panel: kind + ":" + id, onSelect: () => openPanel(kind, id) };
}

export function useBeside(conversation: string) {
  const can = useCan();
  const workspace = useWorkspace().id;
  const canPlan = useHasAll(["plans.list", "plans.get"]) && can("plans.list") && can("plans.get");
  const canCompare = useHas("options.list") && can("options.list");
  const canRead = useHas("profile.get") && can("profile.get");
  const ways = useOp(
    "options.list",
    { conversation_id: conversation },
    { topics: ["plans"], enabled: canCompare },
  );
  const plans = useOp("plans.list", {}, { enabled: canPlan });
  const facts = useOp("profile.get", {}, { topics: ["plans", "profile"], enabled: canRead });
  const plan = canPlan && !plans.error && plans.data?.find((p) => p.conversation_id === conversation);
  const compare = canCompare && !ways.error && ways.data?.some((w) => w.conversation_id === conversation);

  // A CV can be the only source before the owner answers a follow-up. Match
  // the file itself, never a shared filename or a document in a different chat.
  const { messages, reader } = useOpenTranscript(conversation);
  const sources = canRead && !facts.error ? facts.data?.facts : undefined;
  const documents = new Set<string>();
  for (const { origin } of sources ?? []) {
    if (origin.kind === "document" && origin.file_id) documents.add(origin.file_id);
  }
  const about =
    sources?.some((f) => f.origin.kind === "message" && f.origin.conversation_id === conversation) ||
    (documents.size > 0 &&
      !!reader &&
      can("messages.list") &&
      messages.some(
        (m) =>
          m.workspace_id === workspace &&
          m.conversation_id === conversation &&
          m.sender.kind === "owner" &&
          m.parts.some((p) => p.type === "file" && documents.has(p.file_id)),
      ));
  return [
    plan && entry("plan", plan.id, t("Plan"), ClipboardList),
    compare && entry("ways", conversation, t("Ways to earn"), Signpost),
    about && entry("about", "me", t("What we know about you"), Contact),
  ].filter((x) => x !== false && x !== undefined);
}

/** Web keeps its existing links, in the order the owner encounters them. */
export function Beside({ conversation }: { conversation: string }) {
  const all = useBeside(conversation).reverse();
  const narrow = useNarrow();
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
