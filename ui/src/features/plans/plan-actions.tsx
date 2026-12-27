/** What can be done with a plan now: switch it on, pause it, print it, talk about it. */
import { Ellipsis } from "lucide-react";
import { useState } from "react";
import type { File, Plan } from "@/contracts";
import { useAction } from "@/engine";
import { language, t } from "@/i18n";
import { Button, IconButton, Menu, confirm } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { Changes } from "./changes";
import { SwitchOn } from "./switch-on";

export function PlanActions({ plan: p }: { plan: Plan }) {
  const can = useCan();
  const pause = useAction("plans.pause");
  const end = useAction("plans.end");
  const print = useAction("plans.print", { onSuccess: (f) => openPanel("file", (f as File).id) });
  const [changes, setChanges] = useState(false);
  const paper = (format: "pdf" | "docx") =>
    print.mutate({ id: p.id, format, language: language() === "hi" ? "hi" : "en" });
  return (
    <div className="mb-6 flex flex-wrap items-center gap-2">
      <SwitchOn key={p.id} plan={p} />
      {p.state === "active" && can("plans.pause") && (
        <Button busy={pause.isPending} onClick={() => pause.mutate({ id: p.id })}>
          {t("Pause")}
        </Button>
      )}
      {p.conversation_id && (
        <Button asChild>
          <Link to={`/chat/${p.conversation_id}?panel=plan:${p.id}`}>{t("Talk about it")}</Link>
        </Button>
      )}
      {can("plans.print") && (
        <Button busy={print.isPending} onClick={() => paper("pdf")}>
          {t("Save as PDF")}
        </Button>
      )}
      <Menu
        trigger={<IconButton icon={Ellipsis} label={t("More")} />}
        items={[
          can("plans.print") && { label: t("Save as Word"), onSelect: () => paper("docx") },
          p.version > 1 && { label: t("What changed last"), onSelect: () => setChanges(true) },
          can("plans.end") &&
            p.state !== "ended" && {
              label: t("End the plan"),
              danger: true,
              onSelect: () =>
                void confirm({
                  title: t("End this plan?"),
                  about: t(
                    "What starts by itself is stopped. What was made stays, and so does the plan to read.",
                  ),
                  action: t("End it"),
                  danger: true,
                }).then((yes) => yes && end.mutate({ id: p.id })),
            },
        ]}
      />
      {changes && <Changes of="plan" id={p.id} onClose={() => setChanges(false)} />}
    </div>
  );
}
