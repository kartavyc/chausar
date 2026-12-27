import { useState } from "react";
import type { ActionDef, Object as Obj } from "@/contracts";
import { type EngineError, useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, toast, toastError } from "@/kit";

/** What the engine said an action will do, and the mark that says this person was shown it. */
type Shown = { action: ActionDef; seen: string; summary: string };

const wordOf = (e: EngineError, key: string) => {
  const d = e.data as Record<string, unknown> | null;
  return typeof d?.[key] === "string" ? (d[key] as string) : null;
};

/**
 * The buttons a record's type defines. An action that only changes the record itself runs at
 * once. Any other answers first with what it will do; nothing runs until that is shown here and
 * the owner says go ahead, and then exactly the mark that was shown is sent back. A mark is
 * never kept from one press to the next, and never taken from anywhere but the engine's answer.
 */
export function RecordActions({ o }: { o: Obj }) {
  const type = useOp("objects.type_get", { name: o.type });
  const act = useAction("objects.act", { quiet: true });
  const [shown, setShown] = useState<Shown | null>(null);
  const actions = (type.data?.actions ?? []).filter(
    (a) => !a.states?.length || (o.state && a.states.includes(o.state)),
  );
  if (actions.length === 0) return null;

  const press = (action: ActionDef, seen?: string) =>
    act.mutate(
      { id: o.id, action: action.name, seen: seen ?? null },
      {
        onSuccess: () => {
          setShown(null);
          toast(t("Done: {action}", { action: action.title }));
        },
        onError: (e) => {
          const next = wordOf(e, "seen");
          const summary = wordOf(e, "summary");
          if (e.code === "not_allowed_now" && next && summary) setShown({ action, seen: next, summary });
          else {
            setShown(null);
            toastError(e);
          }
        },
      },
    );

  return (
    <section aria-label={t("Actions")} className="flex flex-wrap gap-2">
      {actions.map((a) => (
        <Button
          key={a.name}
          busy={act.isPending && act.variables?.action === a.name && !shown}
          onClick={() => press(a)}
        >
          {a.title}
        </Button>
      ))}
      {shown && (
        <Dialog
          open
          onOpenChange={(open) => !open && setShown(null)}
          title={shown.action.title}
          about={t("Pressing this will do the following. Nothing has happened yet.")}
          width="sm"
          actions={
            <>
              <Button kind="plain" onClick={() => setShown(null)}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" busy={act.isPending} onClick={() => press(shown.action, shown.seen)}>
                {t("Go ahead")}
              </Button>
            </>
          }
        >
          <p className="text-pretty font-medium">{shown.summary}</p>
        </Dialog>
      )}
    </section>
  );
}
