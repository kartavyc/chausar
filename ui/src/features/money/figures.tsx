/** A figure worked out in code, which opens the records it was added up from. */
import type { Figure, Object as Obj } from "@/contracts";
import { useQuery } from "@tanstack/react-query";
import { type EngineError, useCall, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, Load, StateLabel, Table, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useState } from "react";
import { KINDS, useCustomers } from "./parts";
import { nameOf } from "./lists";
import { type Basis, contribution } from "./totals";
import { WORDS } from "./words";

const panelFor = (type: string) =>
  type === "invoice" ? "invoice" : type === "customer" ? "customer" : "doc";

/** The amount as a button when there are records behind it, and as plain text when there are none. */
export function FigureLink({ f, label, basis }: { f: Figure; label?: string; basis?: Basis }) {
  const [open, setOpen] = useState(false);
  if (!Number.isSafeInteger(f.minor)) return <span className="text-base">{t("Amount unavailable")}</span>;
  const text = money(f);
  if (!f.ids.length) return <span className="nums">{text}</span>;
  return (
    <>
      <button
        type="button"
        className="nums max-w-full wrap-anywhere rounded-sm underline decoration-line-strong underline-offset-4 hover:decoration-fg"
        aria-label={label ? `${label}: ${text}. ${t("Show what it is made of")}` : undefined}
        onClick={() => setOpen(true)}
      >
        {text}
      </button>
      {open && (
        <Behind
          ids={f.ids}
          basis={basis}
          title={label ? label + " · " + text : text}
          close={() => setOpen(false)}
        />
      )}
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
        className="nums max-w-full wrap-anywhere rounded-sm underline decoration-line-strong underline-offset-4 hover:decoration-fg"
        aria-label={`${label}: ${n}. ${t("Show who")}`}
        onClick={() => setOpen(true)}
      >
        {n}
      </button>
      {open && <Behind ids={ids} title={label} close={() => setOpen(false)} />}
    </>
  );
}

function Behind({
  ids,
  title,
  close,
  basis,
}: {
  ids: string[];
  title: string;
  close: () => void;
  basis?: Basis;
}) {
  const call = useCall();
  const { id: workspace } = useWorkspace();
  const { byId } = useCustomers();
  const [page, setPage] = useState(0);
  const start = Math.min(page, Math.max(0, Math.ceil(ids.length / 50) - 1)) * 50;
  const shown = ids.slice(start, start + 50);
  const rows = useQuery<{ rows: Obj[] }, EngineError>({
    queryKey: ["behind", workspace, shown],
    queryFn: async () => ({ rows: await Promise.all(shown.map((id) => call("objects.get", { id }))) }),
    meta: { topics: ["objects", "money", "privacy"] },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={title}
      about={t("The records this was added up from.")}
      width="lg"
      actions={
        <>
          {ids.length > 50 && (
            <>
              <Button disabled={start === 0} onClick={() => setPage(start / 50 - 1)}>
                {t("Previous")}
              </Button>
              <span className="nums">
                {start + 1}–{start + shown.length} / {ids.length}
              </span>
              <Button disabled={start + shown.length === ids.length} onClick={() => setPage(start / 50 + 1)}>
                {t("Next")}
              </Button>
            </>
          )}
          <Button onClick={close}>{t("Close")}</Button>
        </>
      }
    >
      {rows.error ? (
        <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
      ) : (
        <Load query={rows} isEmpty={(q) => !q.rows.length} empty={<Empty title={t("Nothing to show")} />}>
          {(q) => (
            <Table
              label={t("Records behind this figure")}
              rows={q.rows}
              id={(r) => r.id}
              className="max-h-[24rem] [&_td]:whitespace-normal [&_td]:wrap-anywhere [&_td_button]:whitespace-normal [&_td_button]:text-left"
              onOpen={(r) => {
                close();
                openPanel(panelFor(r.type), r.id);
              }}
              columns={[
                {
                  id: "title",
                  title: t("What"),
                  cell: (r) => {
                    const title =
                      r.type === "payment" ? nameOf(r, "payment") : r.title || KINDS[r.type]?.() || r.type;
                    const who = byId.get(String(r.fields.customer ?? ""));
                    return who ? who + " · " + title : title;
                  },
                },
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
                    const m = contribution(r, basis);
                    return m ? money(m) : "–";
                  },
                },
              ]}
            />
          )}
        </Load>
      )}
    </Dialog>
  );
}
