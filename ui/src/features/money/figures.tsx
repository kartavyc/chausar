/** A figure worked out in code, which opens the records it was added up from. */
import type { Figure, Object as Obj } from "@/contracts";
import { useQuery } from "@tanstack/react-query";
import { type EngineError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Empty, Load, StateLabel, Table, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useState } from "react";
import { KINDS, amountOf } from "./parts";
import { WORDS } from "./words";

const panelFor = (type: string) =>
  type === "invoice" ? "invoice" : type === "customer" ? "customer" : "doc";

/** The amount as a button when there are records behind it, and as plain text when there are none. */
export function FigureLink({ f, label }: { f: Figure; label?: string }) {
  const [open, setOpen] = useState(false);
  const text = money(f);
  if (!f.ids.length) return <span className="nums">{text}</span>;
  return (
    <>
      <button
        type="button"
        className="nums rounded-sm underline decoration-line-strong underline-offset-4 hover:decoration-fg"
        aria-label={label ? `${label}: ${text}. ${t("Show what it is made of")}` : undefined}
        onClick={() => setOpen(true)}
      >
        {text}
      </button>
      {open && <Behind ids={f.ids} title={label ?? text} close={() => setOpen(false)} />}
    </>
  );
}

/** A count of customers (or anything else with ids) that opens the records. */
export function CountLink({ n, ids, label }: { n: number; ids: string[]; label: string }) {
  const [open, setOpen] = useState(false);
  if (!ids.length) return <span className="nums">{n}</span>;
  return (
    <>
      <button
        type="button"
        className="nums rounded-sm underline decoration-line-strong underline-offset-4 hover:decoration-fg"
        aria-label={`${label}: ${n}. ${t("Show who")}`}
        onClick={() => setOpen(true)}
      >
        {n}
      </button>
      {open && <Behind ids={ids} title={label} close={() => setOpen(false)} />}
    </>
  );
}

function Behind({ ids, title, close }: { ids: string[]; title: string; close: () => void }) {
  const call = useCall();
  // Fifty at most: a figure with more behind it is opened from the list it came from.
  const shown = ids.slice(0, 50);
  const rows = useQuery<{ rows: Obj[] }, EngineError>({
    queryKey: ["behind", shown.join(",")],
    queryFn: async () => ({ rows: await Promise.all(shown.map((id) => call("objects.get", { id }))) }),
    meta: { topics: ["objects", "money"] },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={title}
      about={t("The records this was added up from.")}
      width="lg"
      actions={<Button onClick={close}>{t("Close")}</Button>}
    >
      <Load query={rows} isEmpty={(q) => !q.rows.length} empty={<Empty title={t("Nothing to show")} />}>
        {(q) => (
          <Table
            label={t("Records behind this figure")}
            rows={q.rows}
            id={(r) => r.id}
            className="max-h-[24rem]"
            onOpen={(r) => {
              close();
              openPanel(panelFor(r.type), r.id);
            }}
            columns={[
              { id: "title", title: t("What"), cell: (r) => r.title || r.type },
              {
                id: "type",
                title: t("Kind"),
                cell: (r) => KINDS[r.type]?.() ?? r.type.replaceAll("_", " "),
                hide: "narrow",
              },
              {
                id: "state",
                title: t("State"),
                cell: (r) => (r.state ? <StateLabel state={r.state} words={WORDS} /> : null),
                hide: "narrow",
              },
              {
                id: "amount",
                title: t("Amount"),
                align: "right",
                cell: (r) => {
                  const m = amountOf(r, "total") ?? amountOf(r, "amount");
                  return m ? money(m) : "–";
                },
              },
            ]}
          />
        )}
      </Load>
    </Dialog>
  );
}
