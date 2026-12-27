import { useReactFlow, useViewport } from "@xyflow/react";
import { Search } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, SearchField } from "@/kit";
import type { CardData } from "./card";
import { StepIcon } from "./step-icon";
import { kindNames, nameOf, stepState } from "./words";

// Only this readout needs to redraw while the user moves the canvas.
export function ActualSize() {
  const flow = useReactFlow();
  const value = Math.round(useViewport().zoom * 100) + "%";
  return (
    <Button
      kind="ghost"
      size="sm"
      className="nums min-w-14"
      title={t("Reset zoom to 100%")}
      aria-label={t("{scale} · Reset zoom to 100%", { scale: value })}
      onClick={() => void flow.zoomTo(1)}
    >
      {value}
    </Button>
  );
}

export function FindStep({ items, select }: { items: CardData[]; select: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton icon={Search} label={t("Find a step")} size="sm" onClick={() => setOpen(true)} />
      {open && (
        <Steps
          items={items}
          close={() => setOpen(false)}
          jump={(id) => {
            setOpen(false);
            select(id);
          }}
        />
      )}
    </>
  );
}
function Steps({ items, jump, close }: { items: CardData[]; jump: (id: string) => void; close: () => void }) {
  const [query, setQuery] = useState("");
  const words = query.toLowerCase().trim().split(/\s+/);
  const choices = items
    .map(({ step, detail, run, problem }, i) => {
      const title = nameOf(step);
      const type = t(kindNames[step.kind]);
      const status = run ? stepState(run).text : (problem?.message ?? "");
      return {
        step,
        detail,
        title,
        type,
        status,
        number: i + 1,
        search: [title, type, detail, status, step.id, i + 1].join(" ").toLowerCase(),
      };
    })
    .filter((item) => words.every((w) => item.search.includes(w)));
  return (
    <Dialog open title={t("Find a step")} onOpenChange={close}>
      <div className="sticky -top-4 z-10 bg-surface py-1.5">
        <SearchField
          autoFocus
          placeholder={t("Step name, number or status")}
          value={query}
          onChange={setQuery}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter" && choices[0]) {
              event.preventDefault();
              jump(choices[0].step.id);
            }
            if (event.key === "Escape" && query) {
              event.stopPropagation();
              event.preventDefault();
              setQuery("");
            }
          }}
        />
      </div>
      {!choices.length && (
        <p role="status" className="py-5 text-center text-mute">
          {t("No matching steps")}
        </p>
      )}
      <ol className="divide-y divide-line">
        {choices.map(({ step, number, title, type, detail, status }) => (
          <li key={step.id}>
            <button
              type="button"
              className="flex w-full items-center gap-3 rounded-md px-2 py-2 text-left hover:bg-inner focus-visible:-outline-offset-2"
              onClick={() => jump(step.id)}
            >
              <span className="nums w-6 text-right text-sm text-mute">{number}</span>
              <StepIcon step={step} />
              <span className="min-w-0 flex-1">
                <span className="block font-medium wrap-anywhere">{title}</span>
                <span className="line-clamp-2 text-sm wrap-anywhere text-fg2">
                  {[...new Set([type, detail, status].filter(Boolean))]
                    .filter((x) => x !== title)
                    .join(" · ")}
                </span>
              </span>
            </button>
          </li>
        ))}
      </ol>
    </Dialog>
  );
}
