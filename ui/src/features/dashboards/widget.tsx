import { ModifyRecords } from "./add-records";
import { LiveTable } from "./records";
import { ListTree, MoreHorizontal, X } from "lucide-react";
import { useMemo, useState } from "react";
import type { Dashboard, Query, QueryResult, Receivables, Widget as W } from "@/contracts";
import { useQuery } from "@tanstack/react-query";
import { type EngineError, opQuery, useEngine, useHas, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Chart,
  ErrorNote,
  IconButton,
  List,
  Markdown,
  Menu,
  Row,
  Sheet,
  StateLabel,
  Table,
  Time,
  Waiting,
  confirm,
  count,
  cx,
  money,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { placeOf } from "../records/kinds";
import { WORDS as PEOPLE } from "../customers/words";
import { useCustomers } from "../money/parts";
import { WORDS as MONEY } from "../money/words";
import { useAction } from "@/engine";
import { useMay } from "@/shell/role";
import { isPin, PinnedData } from "./pinned";
import { Watch } from "./alerts";
import { EditWidget, withWidget } from "./edit-widget";
import { GoalLine } from "./goal";
import { Comments } from "./notes";
import { type Shaped, drill, shapeWidget } from "./shape";

const WORDS = { ...MONEY, ...PEOPLE };

/** One widget in its place on the grid. On a phone they stack in order. */
export function Widget({
  w,
  d,
  data,
  loading,
  presenting = false,
}: {
  w: W;
  d: Dashboard;
  data: unknown;
  loading: boolean;
  presenting?: boolean;
}) {
  const l = w.layout ?? { x: 0, y: 0, w: 6, h: 3 };
  const s = useMemo(() => shapeWidget(w, data), [w, data]);
  const [doing, setDoing] = useState<"edit" | "watch" | "talk" | null>(null);
  const height = Math.max(120, l.h * 96 - 100);
  const compact = s.as === "stat" && l.h === 1;
  return (
    <section
      aria-label={t(w.title)}
      className={cx(
        "flex min-w-0 flex-col rounded-lg border border-line bg-surface narrow:[grid-column:auto]! narrow:[grid-row:auto]!",
        compact ? "p-2" : "p-4",
      )}
      style={{ gridColumn: `${l.x + 1} / span ${l.w}`, gridRow: `${l.y + 1} / span ${l.h}` }}
    >
      <header className={cx("flex min-h-7 items-center gap-2", !compact && "mb-2")}>
        <h2
          title={t(w.title)}
          className={cx(
            "min-w-0 flex-1 font-medium",
            s.as === "stat" && !compact ? "line-clamp-3 wrap-anywhere narrow:line-clamp-none" : "truncate",
          )}
        >
          {t(w.title)}
        </h2>
        {!presenting && !isPin(w) && (s.as === "chart" || s.as === "stat") && (
          <Drill key={d.version} title={t(w.title)} s={s} query={w.query} />
        )}
        {!presenting && <Options d={d} w={w} act={setDoing} />}
      </header>
      <div className="min-h-0 flex-1 overflow-auto">
        {data === undefined && loading ? (
          <Waiting rows={2} />
        ) : w.kind === "records" ? (
          <LiveTable w={w} data={data} presenting={presenting} />
        ) : isPin(w) ? (
          <PinnedData w={w} data={data} presenting={presenting} />
        ) : (
          <Body s={s} height={height} title={t(w.title)} presenting={presenting} />
        )}
      </div>
      {doing === "edit" &&
        (w.kind === "records" ? (
          <ModifyRecords d={d} w={w} close={() => setDoing(null)} />
        ) : (
          <EditWidget d={d} w={w} close={() => setDoing(null)} />
        ))}
      {doing === "watch" && <Watch d={d} w={w} data={data} close={() => setDoing(null)} />}
      {doing === "talk" && <Comments d={d} widget={w.id} close={() => setDoing(null)} />}
    </section>
  );
}

/** What can be done to one widget. */
function Options({ d, w, act }: { d: Dashboard; w: W; act: (a: "edit" | "watch" | "talk") => void }) {
  const save = useAction("dashboards.save");
  const may = useMay("dashboards.save");
  const watch = useMay("dashboards.alert_save");
  const canQuery = useMay("objects.query");
  const canRead = useMay("objects.type_get");
  const comment = useMay("dashboards.comment");
  if (!may && !watch && !comment) return null;
  return (
    <Menu
      label={t("About {widget}", { widget: t(w.title) })}
      trigger={
        <IconButton icon={MoreHorizontal} size="sm" label={t("About {widget}", { widget: t(w.title) })} />
      }
      items={[
        may &&
          (w.kind !== "records" || (canQuery && canRead)) && {
            label: w.kind === "records" ? t("Edit live table") : t("Change it"),
            onSelect: () => act("edit"),
          },
        watch &&
          w.kind !== "records" &&
          !isPin(w) && {
            label: t("Watch this number"),
            disabled: w.kind === "text",
            onSelect: () => act("watch"),
          },
        { label: t("Comments"), onSelect: () => act("talk") },
        "separator",
        may && {
          label: t("Take it off this dashboard"),
          onSelect: async () => {
            if (
              await confirm({
                title: t("Take {widget} off?", { widget: t(w.title) }),
                about: t("It can be brought back from an earlier version."),
                action: t("Take it off"),
              })
            )
              save.mutate({
                id: d.id,
                title: d.title,
                version: d.version,
                note: t("Took off {widget}", { widget: w.title }),
                pages: withWidget(d, w.id ?? "", null),
              });
          },
        },
      ]}
    />
  );
}

function Body({
  s,
  height,
  title,
  presenting,
}: {
  s: Shaped;
  height: number;
  title: string;
  presenting: boolean;
}) {
  switch (s.as) {
    case "stat":
      return (
        <div className="@container">
          <p
            className="nums text-2xl font-semibold wrap-anywhere"
            style={{ fontSize: `clamp(1rem, ${165 / s.value.length}cqi, var(--text-2xl))` }}
          >
            {s.value}
            {s.sub && <span className="ml-2 text-sm font-normal text-mute">{s.sub}</span>}
          </p>
        </div>
      );
    case "values":
      return (
        <div className="space-y-2">
          {s.mixed && (
            <p className="text-sm text-fg2">
              {t("No single scale fits these values. Each amount keeps its own unit.")}
            </p>
          )}
          <dl className="divide-y divide-line">
            {s.rows.map((row, i) => (
              <div className="flex flex-wrap justify-between gap-x-3 py-2" key={i}>
                <dt className="text-fg2 wrap-anywhere">{row.label}</dt>
                <dd className="nums font-medium">{row.value}</dd>
              </div>
            ))}
          </dl>
          {s.of && (
            <p className="text-xs text-mute">
              {t("{shown} of {n} groups shown", { shown: count(s.shown), n: count(s.of) })}
            </p>
          )}
        </div>
      );
    case "chart": {
      const m = s.currency;
      const chart = s.series.every((x) => x.values.every((n) => n === 0 || n === null)) ? (
        <p>{t("All recorded values are zero.")}</p>
      ) : (
        <Chart
          kind={s.kind}
          label={title}
          labels={s.labels}
          series={s.series}
          height={height}
          format={m ? (n) => money({ minor: n, currency: m }) : undefined}
          tick={m ? (n) => money({ minor: n, currency: m }, { compact: true }) : undefined}
        />
      );
      return s.of ? (
        <>
          {chart}
          <p className="mt-1 text-xs text-mute">
            {t("{shown} of {n} groups shown", { shown: count(s.labels.length), n: count(s.of) })}
          </p>
        </>
      ) : (
        chart
      );
    }
    case "rows":
      return s.rows.length ? (
        <List>
          {s.rows.map((r) => (
            <Row
              key={r.id}
              title={r.title}
              meta={
                <>
                  {r.state && <StateLabel state={r.state} words={WORDS} />}
                  <Time at={r.updated_at} />
                </>
              }
              onOpen={!presenting && canOpen(r.type) ? () => openPanel(r.type, r.id) : undefined}
            />
          ))}
        </List>
      ) : (
        <p className="text-sm text-mute">{t("Nothing here yet")}</p>
      );
    case "goal":
      return <GoalLine g={s.goal} />;
    case "owed":
      return <Owed title={title} owed={s.owed} presenting={presenting} />;
    case "insights":
      return s.list.length ? (
        <List>
          {s.list.map((i) => (
            <Row key={i.id} title={i.title} sub={i.body} meta={<StateLabel state={i.state} />} />
          ))}
        </List>
      ) : (
        <p className="text-sm text-mute">{t("Nothing needs attention")}</p>
      );
    case "text":
      return presenting ? <p className="whitespace-pre-wrap">{s.text}</p> : <Markdown text={s.text} />;
    case "note":
      return <p className="text-sm text-mute">{s.text}</p>;
  }
}

/** Chart groups and the underlying records for a group or total. */
function Drill({
  title,
  s,
  query,
}: {
  title: string;
  s: Extract<Shaped, { as: "chart" | "stat" }>;
  query: unknown;
}) {
  const [open, setOpen] = useState(false);
  // Groups can move when records change. Never follow a bar by its old position.
  const [selected, select] = useState<{ label: string; key: Record<string, unknown> }>();
  const available = useHas("objects.query");
  const canRead = useMay("objects.query");
  const online = useStatus().state === "online";
  const q = available && canRead && online ? drill(query, selected?.key ?? {}) : null;
  if (s.as === "stat" && !q) return null;
  const fmt = (n: number) =>
    s.as === "chart" && s.currency ? money({ minor: n, currency: s.currency }) : count(n);
  const show = (value: boolean) => {
    if (!value) select(undefined);
    setOpen(value);
  };
  return (
    <>
      <IconButton
        icon={ListTree}
        size="sm"
        label={s.as === "chart" ? t("See the numbers and records") : t("See source records")}
        onClick={() => show(true)}
      />
      <Sheet open={open} onOpenChange={show} title={title}>
        <header className="flex h-12 shrink-0 items-center border-b border-line px-5">
          <h2 className="flex-1 truncate font-semibold">{selected?.label ?? title}</h2>
          <IconButton icon={X} size="sm" label={t("Close")} onClick={() => show(false)} />
        </header>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-3">
          {s.as === "chart" && !selected ? (
            <List>
              {s.labels.map((l, i) => (
                <Row
                  key={`${l}${i}`}
                  title={l}
                  meta={
                    <span className="nums">
                      {s.series
                        .map((x) => (x.values[i] == null ? t("No recorded value") : fmt(x.values[i])))
                        .join(" · ")}
                    </span>
                  }
                  onOpen={
                    q && s.keys[i] && drill(query, s.keys[i])
                      ? () => select({ label: l, key: s.keys[i]! })
                      : undefined
                  }
                />
              ))}
            </List>
          ) : q ? (
            <Records query={q} back={selected ? () => select(undefined) : undefined} />
          ) : (
            <p>{t("Reconnect to see the source records.")}</p>
          )}
        </div>
      </Sheet>
    </>
  );
}

function Records({ query, back }: { query: Query; back?: () => void }) {
  const [offset, setOffset] = useState(0);
  const limit = 50;
  // These are full source records, unlike the projected live table. Release
  // them when the sheet closes and ask again under the next reader's access.
  const options = opQuery(useEngine(), useWorkspace().id, "objects.query", { ...query, offset, limit }, [
    "objects",
    "object_types",
    "permissions",
  ]);
  const rows = useQuery<QueryResult, EngineError>({
    ...options,
    queryKey: [...options.queryKey, "dashboard"],
    gcTime: 0,
    refetchOnMount: "always",
    refetchInterval: 60_000,
  });
  const canOpenRecord = useMay("objects.get");
  const total = rows.data?.total ?? 0;
  return (
    <>
      {back && (
        <button type="button" className="mb-2 text-sm text-link" onClick={back}>
          {t("Back to all")}
        </button>
      )}
      {rows.error ? (
        <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
      ) : rows.data ? (
        <>
          <div className="flex flex-wrap items-center gap-2 text-sm text-fg2">
            <span className="mr-auto">{t("Matching records: {n}", { n: count(total) })}</span>
            {offset > 0 && (
              <Button size="sm" onClick={() => setOffset(offset - limit)}>
                {t("Previous")}
              </Button>
            )}
            {offset + limit < total && (
              <Button size="sm" onClick={() => setOffset(offset + limit)}>
                {t("Next")}
              </Button>
            )}
          </div>
          <List>
            {(rows.data.rows ?? []).map((r) => (
              <Row
                key={r.id}
                title={r.title}
                meta={r.state && <StateLabel state={r.state} words={WORDS} />}
                onOpen={canOpenRecord && canOpen(placeOf(r)) ? () => openPanel(placeOf(r), r.id) : undefined}
              />
            ))}
          </List>
        </>
      ) : (
        <Waiting rows={3} />
      )}
    </>
  );
}

/** Open invoices, with who is to pay each. */
function Owed({ title, owed, presenting }: { title: string; owed: Receivables; presenting: boolean }) {
  const { byId } = useCustomers();
  return owed.invoices.length ? (
    <Table
      label={title}
      rows={owed.invoices}
      id={(r) => r.invoice}
      className="max-h-full"
      onOpen={presenting ? undefined : (r) => openPanel("invoice", r.invoice)}
      columns={[
        { id: "n", title: t("Invoice"), cell: (r) => r.number ?? t("Draft") },
        { id: "who", title: t("Customer"), cell: (r) => byId.get(r.customer ?? "") ?? "–" },
        {
          id: "late",
          title: t("Late"),
          align: "right",
          cell: (r) => (r.days_late > 0 ? t("{n} days", { n: r.days_late }) : t("Not yet due")),
          sort: (r) => r.days_late,
        },
        {
          id: "owed",
          title: t("Owed"),
          align: "right",
          cell: (r) => money({ minor: r.minor, currency: r.currency }),
          sort: (r) => r.minor,
        },
      ]}
    />
  ) : (
    <p className="text-sm text-mute">{t("Nobody owes you anything")}</p>
  );
}
