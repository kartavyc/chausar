/**
 * What an agent put in a message to look at (`card` parts): the thing itself, small and quiet, with
 * a way to open it in full. Each says when it is loading, when it is gone and when this device may
 * not see it, instead of an empty box.
 */
import { ArrowUpRight } from "lucide-react";
import { lazy, Suspense, type ReactNode } from "react";
import type { CardKind, Dashboard, Object as Record_, Task, WorkflowView } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, StateLabel, Time, cx } from "@/kit";
import { show } from "@/kit/view";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { Settle } from "@/features/activity/settle";
import { shape } from "@/features/dashboards/shape";
import { kindNames, workflowWords } from "@/features/workflows/words";
import { taskWords } from "@/features/work/words";

/** The kinds drawn here. The others are a button that opens them. */
export const drawn: CardKind[] = ["dashboard", "workflow", "asset", "object", "task", "receipt"];

const thing: Record<string, string> = {
  dashboard: "dashboard",
  workflow: "workflow",
  asset: "picture or video",
  object: "record",
  task: "task",
  receipt: "outside action",
};

type Q = { isPending: boolean; error: { code?: string } | null };

/** The frame every card shares, with its title, what it is, and Open. */
function Frame({
  kind,
  open,
  title,
  label,
  state,
  children,
}: {
  kind: CardKind;
  /** Where Open goes. None where there is nowhere to see more. */
  open?: () => void;
  title?: ReactNode;
  label?: string;
  state?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <section
      aria-label={typeof title === "string" ? title : t(thing[kind] ?? kind)}
      className="my-2 max-w-xl rounded-lg border border-line bg-surface p-3"
    >
      <header className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="text-xs text-mute">{label ?? t(cap(thing[kind] ?? kind))}</p>
          {title && <p className="font-medium wrap-anywhere">{title}</p>}
        </div>
        {state}
        {open && (
          <Button size="sm" kind="ghost" onClick={open} className="-mr-1 shrink-0">
            {t("Open")}
            <ArrowUpRight size={14} className="text-mute" aria-hidden />
          </Button>
        )}
      </header>
      {children && <div className="mt-2">{children}</div>}
    </section>
  );
}
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** Loading, gone or not for this device: said, never an empty box. Null when there is data. */
function Unready({ q, kind }: { q: Q; kind: CardKind }) {
  const what = t(thing[kind] ?? kind);
  const text = q.isPending
    ? t("Loading…")
    : q.error?.code === "not_found"
      ? t("This {thing} is gone.", { thing: what })
      : q.error?.code === "denied"
        ? t("This device may not see this {thing}.", { thing: what })
        : t("This {thing} could not be loaded.", { thing: what });
  return (
    <p
      className={cx(
        "my-2 max-w-xl rounded-lg border border-line px-3 py-2 text-sm text-mute",
        q.isPending && "animate-pulse",
      )}
      role={q.isPending ? "status" : undefined}
    >
      {text}
    </p>
  );
}

export function Attached({ kind, id }: { kind: CardKind; id: string }) {
  switch (kind) {
    case "dashboard":
      return <DashboardCard id={id} />;
    case "workflow":
      return <WorkflowCard id={id} />;
    case "asset":
      return <AssetCard id={id} />;
    case "object":
      return <RecordCard id={id} />;
    case "task":
      return <TaskCard id={id} />;
    case "receipt":
      return <ReceiptCard id={id} />;
    default:
      return null;
  }
}

/** Its first figures, and when they were worked out. */
function DashboardCard({ id }: { id: string }) {
  const d = useOp("dashboards.get", { id });
  const page = d.data?.pages[0];
  const data = useOp("dashboards.data", { id, page: page?.id ?? null }, { enabled: Boolean(d.data) });
  if (!d.data) return <Unready q={d} kind="dashboard" />;
  const figures = figuresOf(d.data, data.data);
  return (
    <Frame kind="dashboard" open={() => go(`/dashboards/${id}`)} title={t(d.data.title)}>
      {data.isPending ? (
        <p className="text-sm text-mute" role="status">
          {t("Working out the numbers…")}
        </p>
      ) : !figures.length ? (
        <p className="text-sm text-mute">{t("Open it to see the charts.")}</p>
      ) : (
        <dl className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-2">
          {figures.map((f) => (
            <div key={f.title} className="min-w-0 rounded-md bg-inner px-2.5 py-2">
              <dt className="truncate text-xs text-mute">{f.title}</dt>
              <dd className="nums truncate text-lg font-semibold">{f.value}</dd>
            </div>
          ))}
        </dl>
      )}
      {data.dataUpdatedAt > 0 && (
        <p className="mt-2 text-xs text-mute">
          {t("Worked out")} <Time at={data.dataUpdatedAt} />
        </p>
      )}
    </Frame>
  );
}
const figuresOf = (d: Dashboard, data: Record<string, unknown> | undefined) =>
  (d.pages[0]?.widgets ?? [])
    .map((w) => {
      const op = w.query && typeof w.query === "object" && "op" in w.query ? String(w.query.op) : undefined;
      const s = shape(w.kind, data?.[w.id ?? ""], w.options, op);
      return s.as === "stat" ? { title: t(w.title), value: s.value } : null;
    })
    .filter((f): f is { title: string; value: string } => f !== null)
    .slice(0, 4);

/** Its steps in order from the start, and whether it is live. */
function WorkflowCard({ id }: { id: string }) {
  const w = useOp("workflows.get", { id });
  if (!w.data) return <Unready q={w} kind="workflow" />;
  const steps = inOrder(w.data);
  return (
    <Frame
      kind="workflow"
      open={() => go(`/workflows/${id}`)}
      title={w.data.title}
      state={<StateLabel state={w.data.state} words={workflowWords} />}
    >
      <ol className="flex flex-col gap-0.5 text-sm">
        {steps.slice(0, 6).map((s, i) => (
          <li key={s.id} className="flex gap-2">
            <span className="nums w-4 shrink-0 text-right text-mute">{i + 1}</span>
            <span className="min-w-0 truncate">
              {s.title?.trim() || t(kindNames[s.kind as keyof typeof kindNames])}
            </span>
            {s.title?.trim() && (
              <span className="shrink-0 text-mute">{t(kindNames[s.kind as keyof typeof kindNames])}</span>
            )}
          </li>
        ))}
      </ol>
      {steps.length > 6 && (
        <p className="mt-1 text-sm text-mute">{t("and {n} more steps", { n: steps.length - 6 })}</p>
      )}
    </Frame>
  );
}
type Step = NonNullable<WorkflowView["definition"]["nodes"]>[number];
/** From the trigger along the lines, each step once; any left over after. */
function inOrder(w: WorkflowView): Step[] {
  const nodes = w.definition.nodes ?? [];
  const edges = w.definition.edges ?? [];
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const seen = new Set<string>();
  const out: Step[] = [];
  const queue = nodes.filter((n) => n.kind === "trigger").map((n) => n.id);
  while (queue.length) {
    const id = queue.shift() as string;
    const n = byId.get(id);
    if (!n || seen.has(id)) continue;
    seen.add(id);
    out.push(n);
    for (const e of edges) if (e.from === id) queue.push(e.to);
  }
  return [...out, ...nodes.filter((n) => !seen.has(n.id))];
}

/** A picture to look at or a video to play, with approve and make again where those exist. */
const ChatAsset = lazy(() => import("@/features/content/chat-asset"));
export function AssetCard({ id }: { id: string }) {
  const workspace = useWorkspace();
  const may = useMay("content.asset_get");
  const supported = useHas("content.asset_get");
  const a = useOp("content.asset_get", { id }, { enabled: may, topics: ["content"] });
  if (!may || !supported || (a.data && a.data.asset.id !== id))
    return <Unready q={{ isPending: false, error: { code: may ? "unavailable" : "denied" } }} kind="asset" />;
  if (!a.data || a.error) return <Unready q={a} kind="asset" />;
  const asset = a.data.asset;
  const label = asset.kind === "video" ? t("Video") : asset.kind === "image" ? t("Picture") : undefined;
  return (
    <Frame kind="asset" title={asset.name} label={label}>
      <Suspense fallback={<p className="text-sm text-mute">{t("Loading…")}</p>}>
        <ChatAsset
          key={JSON.stringify([
            workspace.id,
            asset.id,
            asset.state,
            asset.sha256,
            asset.provenance.generation_id,
          ])}
          asset={asset}
        />
      </Suspense>
    </Frame>
  );
}

/** Its main fields: the ones its type marks important, else the first few. */
function RecordCard({ id }: { id: string }) {
  const o = useOp("objects.get", { id });
  const type = useOp("objects.type_get", { name: o.data?.type ?? "" }, { enabled: Boolean(o.data) });
  if (!o.data) return <Unready q={o} kind="object" />;
  const rows = mainFields(o.data, type.data?.fields);
  return (
    <Frame
      kind="object"
      open={canOpen(o.data.type) ? () => openPanel(o.data?.type ?? "", id) : undefined}
      title={o.data.title}
      // A record that is simply in use says nothing more.
      state={o.data.state && o.data.state !== "active" ? <StateLabel state={o.data.state} /> : undefined}
    >
      {type.data?.title && <p className="-mt-1 mb-1 text-xs text-mute">{t(type.data.title)}</p>}
      {rows.length > 0 && (
        <dl className="grid grid-cols-[minmax(5rem,auto)_1fr] gap-x-3 gap-y-0.5 text-sm">
          {rows.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-mute">{k}</dt>
              <dd className="min-w-0 truncate">{v}</dd>
            </div>
          ))}
        </dl>
      )}
    </Frame>
  );
}
function mainFields(
  o: Record_,
  defs: { key: string; title: string; important?: boolean; removed?: boolean }[] = [],
) {
  const live = defs.filter((d) => !d.removed);
  const chosen = live.some((d) => d.important) ? live.filter((d) => d.important) : live;
  const keys = chosen.length
    ? chosen.map((d) => [d.key, t(d.title)] as const)
    : Object.keys(o.fields).map((k) => [k, k] as const);
  return keys
    .filter(([k]) => o.fields[k] !== undefined && o.fields[k] !== null && o.fields[k] !== "")
    .slice(0, 4)
    .map(([k, title]) => [title, show(o.fields[k])] as const);
}

/** Something done outside. Show the same recovery choices as in Activity. */
function ReceiptCard({ id }: { id: string }) {
  const r = useOp("receipts.get", { id });
  if (!r.data) return <Unready q={r} kind="receipt" />;
  return (
    <Frame
      kind="receipt"
      open={canOpen("receipt") ? () => openPanel("receipt", id) : undefined}
      title={said(r.data.summary)}
      state={<StateLabel state={r.data.state} />}
    >
      <Settle receipt={r.data} />
    </Frame>
  );
}

function TaskCard({ id }: { id: string }) {
  const task = useOp("tasks.get", { id }, { topics: ["tasks", "runs"] });
  if (!task.data) return <Unready q={task} kind="task" />;
  const x: Task = task.data;
  return (
    <Frame
      kind="task"
      open={() => openPanel("task", id)}
      title={x.title}
      state={<StateLabel state={x.state} words={taskWords} />}
    >
      {(x.problem || x.result || x.due_at) && (
        <p className="text-sm text-fg2">
          {x.problem ?? x.result}
          {x.due_at && !x.problem && !x.result && (
            <>
              {t("Due")} <Time at={x.due_at} />
            </>
          )}
        </p>
      )}
    </Frame>
  );
}
