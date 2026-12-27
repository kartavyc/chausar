/**
 * In a conversation where somebody is finding their work: what we know, the ways to earn and the plan,
 * each one tap away once there is something in it.
 */
import { Signpost } from "lucide-react";
import { useHas, useOp } from "@/engine";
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
  // What we know is worth a place here only where it came from here or is being used here.
  const about = facts.data?.facts.some(
    (f) => f.origin.kind === "message" && f.origin.conversation_id === conversation,
  );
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
