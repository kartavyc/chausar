import type { WorkflowEdge } from "./data-ports";
import { t } from "@/i18n";
import { Button, Dialog, Keys } from "@/kit";
import { type Def, type NewStep, find, outlets, portOf, waysOut } from "./model";
import { nameOf } from "./words";

export type Insertion = { def: Def; step: NewStep; on: WorkflowEdge };

/** No change to the graph until the user says which answer continues the old path. */
export function ChooseWay({
  insertion,
  current,
  pick,
  close,
}: {
  insertion: Insertion;
  current: Def;
  pick: (port: string) => void;
  close: () => void;
}) {
  const { def, step, on } = insertion;
  const source = find(def, on.from);
  const path = source && waysOut(source).find((p) => p.id === portOf(on))?.label;
  const next = nameOf(find(def, on.to));
  return (
    <Dialog
      open
      title={t("Which path continues to “{next}”?", { next })}
      about={[nameOf(source), path, step.title].filter(Boolean).join(" → ")}
      onOpenChange={(open) => !open && close()}
      actions={<Button onClick={close}>{t("Cancel")}</Button>}
    >
      {current !== def ? (
        <p role="alert">{t("This line changed. Choose it again.")}</p>
      ) : (
        <>
          <p className="mb-3 text-sm text-fg2">{t("The other paths will stay open for you to connect.")}</p>
          <div className="flex flex-wrap gap-2">
            {outlets(step).map((p) => (
              <Button key={p.id} onClick={() => pick(p.id)}>
                {p.label || t("Continue")}
              </Button>
            ))}
          </div>
        </>
      )}
    </Dialog>
  );
}

export function EditingHelp({ close }: { close: () => void }) {
  const commands = [
    [t("Undo"), "mod+z"],
    [t("Redo"), "mod+shift+z"],
    [t("Select all steps"), "mod+a"],
    [t("Make a copy"), "mod+d"],
    [t("Copy"), "mod+c"],
    [t("Cut"), "mod+x"],
    [t("Paste"), "mod+v"],
    [t("Remove"), "delete"],
    [t("Clear selection"), "escape"],
  ] as const;
  return (
    <Dialog open title={t("Editing shortcuts")} onOpenChange={(open) => !open && close()}>
      <div className="space-y-3">
        <p>
          {t(
            "Drop a step onto a highlighted line, or use the + on the line to insert a new or unconnected step.",
          )}
        </p>
        <p>
          {t(
            "On the canvas, hold Shift and drag to select several steps. Remove a line to disconnect steps without deleting them.",
          )}
        </p>
        <dl className="divide-y divide-line">
          {commands.map(([label, combo]) => (
            <div key={combo} className="flex items-center justify-between py-1.5">
              <dt>{label}</dt>
              <dd>
                <Keys combo={combo} />
              </dd>
            </div>
          ))}
        </dl>
        <p className="text-sm text-fg2">
          {t(
            "Copy and cut include the selected steps’ settings on your clipboard. Cut also removes the steps.",
          )}
        </p>
      </div>
    </Dialog>
  );
}
