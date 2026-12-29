import { reportOf } from "./report-data";
import { ReportTabs } from "./report-view";
import { useBoardData } from "./board-data";
import {
  ArrowLeft,
  ArrowRight,
  Expand,
  LayoutGrid,
  Maximize2,
  MessageCircleQuestion,
  RefreshCw,
  X,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Dashboard, Page, PageQuestionReview, PageQuestionTarget, Widget as Card } from "@/contracts";
import { useAction, useHasAll, useEvents, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, IconButton, Textarea, Time, cx, money } from "@/kit";
import { Link } from "@/shell/router";
import { useMay } from "@/shell/role";
import { useNarrow } from "@/shell/layout";
import { shapeWidget } from "./shape";
import { isPin } from "./pinned";
import { Widget } from "./widget";

export function Present({
  d,
  start,
  show,
  setShow,
}: {
  d: Dashboard;
  start: Page;
  show: boolean;
  setShow: (next: boolean) => void;
}) {
  return (
    <>
      <IconButton icon={Maximize2} label={t("Full screen")} onClick={() => setShow(true)} />
      {show && <Show d={d} start={start} close={() => setShow(false)} />}
    </>
  );
}

export function Show({
  d,
  start,
  close,
  liveWorkspace,
}: {
  d: Dashboard;
  start: Page;
  close: () => void;
  liveWorkspace?: string;
}) {
  const [chosen, set] = useState(start.id);
  const [rotate, auto] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const view = useRef<HTMLDivElement>(null);
  const index = Math.max(
    0,
    d.pages.findIndex((p) => p.id === chosen),
  );
  const page = d.pages[index] ?? start;
  const live = liveWorkspace !== undefined;
  const report = reportOf(page);
  const data = useBoardData(d, page, live);
  const [boardLayout, setBoardLayout] = useState(false);
  const metrics = !data.error && presentationMetrics(page, data.data);
  const narrow = useNarrow();
  const layoutIcon = boardLayout ? Expand : LayoutGrid;
  const layoutLabel = boardLayout ? t("Enlarge figures") : t("Use board layout");
  const [full, setFull] = useState(false);
  const [refused, setRefused] = useState(false);
  const request = () => void view.current?.requestFullscreen?.().catch(() => setRefused(true));
  const step = (n: number) => set(d.pages[(index + n + d.pages.length) % d.pages.length]?.id);
  useEffect(() => {
    if (!rotate) return;
    const next = setTimeout(() => set(d.pages[(index + 1) % d.pages.length]?.id), 20000);
    return () => clearTimeout(next);
  }, [rotate, index, d.pages]);
  // Keep a full-window modal in webviews where the native fullscreen request is unavailable.
  useLayoutEffect(() => {
    const shell = dialog.current!;
    const box = view.current!;
    shell.showModal();
    const leave = () => {
      setFull(document.fullscreenElement === box);
      if (!live && !document.fullscreenElement && shell.open) shell.close();
    };
    box.addEventListener("fullscreenchange", leave);
    // A link opens without a user gesture. Only a click can request native fullscreen.
    if (!live && document.fullscreenEnabled) request();
    return () => {
      box.removeEventListener("fullscreenchange", leave);
      if (document.fullscreenElement === box) void document.exitFullscreen().catch(() => undefined);
      if (shell.open) shell.close();
    };
  }, [live]);
  return (
    <dialog
      ref={dialog}
      aria-label={t("Dashboard presentation")}
      onClose={(e) => {
        if (!e.currentTarget.open) close();
      }}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          step(e.key === "ArrowRight" ? 1 : -1);
        } else if (e.key === "Escape") {
          e.preventDefault();
          close();
        }
      }}
      className="fixed inset-0 m-0 h-dvh max-h-none w-screen max-w-none bg-bg text-fg"
    >
      <div ref={view} className="flex h-full w-full flex-col bg-bg text-fg">
        <header className="flex flex-wrap items-center gap-2 border-b border-line px-5 py-3">
          <div className="min-w-32 flex-1">
            <h1 className="truncate text-lg font-semibold">{t(d.title)}</h1>
            {live && (
              <p className="truncate text-sm text-fg2">{t("Live · {name}", { name: liveWorkspace })}</p>
            )}
            {data.dataUpdatedAt > 0 && !report && (
              <p className="text-sm text-mute">
                {t("Figures last checked")} <Time clock at={data.dataUpdatedAt} />
              </p>
            )}
          </div>
          {d.pages.length > 1 && (
            <>
              <IconButton label={t("Previous page")} icon={ArrowLeft} onClick={() => step(-1)} />
              <p className="max-w-52 truncate" aria-live="polite">
                {t(page.title)} · {index + 1}/{d.pages.length}
              </p>
              <IconButton label={t("Next page")} icon={ArrowRight} onClick={() => step(1)} />
              <Button size="sm" aria-pressed={rotate} onClick={() => auto(!rotate)}>
                {rotate ? t("Pause slides") : t("Rotate every 20 seconds")}
              </Button>
            </>
          )}
          {metrics &&
            (narrow ? (
              <IconButton
                icon={layoutIcon}
                label={layoutLabel}
                onClick={() => setBoardLayout(!boardLayout)}
              />
            ) : (
              <Button size="sm" icon={layoutIcon} onClick={() => setBoardLayout(!boardLayout)}>
                {layoutLabel}
              </Button>
            ))}
          <IconButton
            icon={RefreshCw}
            disabled={data.isFetching}
            label={t("Refresh dashboard")}
            onClick={() => void data.refetch()}
          />
          {live && !full && !refused && document.fullscreenEnabled && (
            <IconButton icon={Maximize2} label={t("Full screen")} onClick={request} />
          )}
          {live && refused && (
            <p role="status" className="text-sm text-mute">
              {t("Full screen is unavailable here.")}
            </p>
          )}
          <IconButton icon={X} label={t("End presentation")} onClick={close} />
        </header>
        <div hidden={!report || !!data.error} className="min-h-0 flex-1 overflow-auto p-6 narrow:p-3">
          {!data.error && <ReportTabs d={d} page={page} data={data.data} presenting />}
        </div>
        {(!report || data.error) && (
          <div key={page.id} className="min-h-0 flex-1 overflow-auto p-6 narrow:p-3">
            {data.error ? (
              <ErrorNote error={data.error} onRetry={() => void data.refetch()} />
            ) : metrics && !boardLayout ? (
              <MetricDisplay metrics={metrics} />
            ) : (
              <div className="grid grid-cols-12 gap-4 [grid-auto-rows:5rem] narrow:grid-cols-1 narrow:[grid-auto-rows:auto]">
                {(page.widgets ?? []).map((w) => (
                  <Widget
                    key={w.id}
                    d={d}
                    w={w}
                    presenting
                    data={data.data?.[w.id ?? ""]}
                    loading={data.isPending}
                  />
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </dialog>
  );
}

type Metric = { id?: string; title: string; value: string; sub?: string };

// The engine stores auto-placed stats in 3×2 slots. Respect custom positions,
// mixed units, notes, errors and reports by keeping their regular grid.
function presentationMetrics(page: Page, data?: Record<string, unknown>) {
  const cards = page.widgets;
  if (!data || !cards?.length || cards.length > 2) return;
  const metrics: Metric[] = [];
  for (const [i, w] of cards.entries()) {
    const l = w.layout;
    if (w.kind !== "stat" || isPin(w) || !l || l.x !== i * 3 || l.y !== 0 || l.w !== 3 || l.h !== 2) return;
    const s = shapeWidget(w, data[w.id ?? ""]);
    if (s.as !== "stat") return;
    metrics.push({ id: w.id, title: t(w.title), value: s.value, sub: s.sub });
  }
  return metrics;
}

function MetricDisplay({ metrics }: { metrics: Metric[] }) {
  // Keep paired values visually related even if one is a long formatted amount.
  const longest = Math.max(...metrics.map((m) => m.value.length));
  const scale = Math.min(29, 265 / longest);
  const size = (width: number) => `clamp(1.125rem, min(28dvh, ${width}cqi), 18rem)`;
  return (
    <div
      className={cx(
        "grid min-h-full auto-rows-fr gap-4 narrow:gap-3",
        metrics.length === 2 && "grid-cols-2 narrow:grid-cols-1",
      )}
    >
      {metrics.map(({ id, title, value, sub }) => (
        <section
          key={id}
          aria-label={title}
          className="@container grid min-w-0 grid-rows-[1fr_auto_1fr] place-items-center gap-4 rounded-xl border border-line bg-surface p-6 text-center narrow:p-4"
        >
          <h2 className="max-w-full self-end text-[clamp(1.25rem,4cqi,2.5rem)] leading-snug font-medium text-balance wrap-anywhere text-fg2">
            {title}
          </h2>
          <div
            className="grid w-full place-items-center"
            style={{ minHeight: `calc(1.375 * ${size(scale)})` }}
          >
            <p
              className="nums max-w-full font-semibold leading-snug tracking-tight wrap-anywhere"
              style={{ fontSize: size(Math.min(scale, 165 / value.length)) }}
            >
              {value}
            </p>
          </div>
          {sub && <p className="max-w-full self-start text-xl text-fg2 wrap-anywhere">{sub}</p>}
        </section>
      ))}
    </div>
  );
}

// Send only the figures the page presents. Omit source records, keys, notes and customer lists.
function figures(w: Card, input: unknown) {
  if (isPin(w) || w.kind === "records" || w.kind === "chart") return null;
  const s = shapeWidget(w, input);
  switch (s.as) {
    case "stat":
      return s.value;
    case "chart":
      return s.labels.map((label, i) => ({
        label,
        values: s.series.map((x) => {
          const n = x.values[i];
          return {
            name: x.name,
            value: s.currency && n != null ? money({ minor: n, currency: s.currency }) : n,
          };
        }),
      }));
    case "rows":
      return { count: s.total };
    case "goal":
      return {
        currency: s.goal.currency,
        paidMinor: s.goal.paid.minor,
        owedMinor: s.goal.owed.minor,
        goalMinor: s.goal.goal_minor,
      };
    case "owed":
      return Object.values(s.owed.total).map((v) => money({ minor: v.minor, currency: v.currency }));
    case "insights":
      return { count: s.list.length };
    default:
      return null;
  }
}

type Context = { review: PageQuestionReview; checked: number; figures: string };

export function Question({
  d,
  page,
  data,
  at,
}: {
  d: Dashboard;
  page: Page;
  data?: Record<string, unknown>;
  at: number;
}) {
  const [context, set] = useState<Context | null>(null);
  const may = useMay("dashboards.page_ask");
  const available = useHasAll(["dashboards.page_question", "dashboards.page_ask", "agents.ask"]);
  const target = { id: d.id, page: page.id ?? "", version: d.version };
  const enabled = may && available && !!page.id;
  const route = useOp("dashboards.page_question", target, {
    enabled,
    topics: ["devices", "agents", "conversations", "account", "account_sessions"],
  });
  useEvents((event) => {
    if (["account", "account_sessions", "devices"].includes(event.topic)) set(null);
  });
  if (!enabled) return null;
  const review = route.error ? undefined : route.data;
  const hasFigures = page.widgets?.some(
    (w) => !isPin(w) && !["text", "records", "report", "chart"].includes(w.kind),
  );
  if (!hasFigures && !review?.conversation_id && !context) return null;
  const open = () => {
    if (!review) return;
    const items = (page.widgets ?? [])
      .map((w) => ({ title: t(w.title), value: figures(w, data?.[w.id ?? ""]) }))
      .filter((row) => row.value != null);
    set({ review, checked: at, figures: items.length ? JSON.stringify(items, null, 2) : "" });
  };
  return (
    <>
      <IconButton
        icon={MessageCircleQuestion}
        label={
          route.error
            ? t("Access or the chat changed. Reopen the page before asking.")
            : t("Ask about this page")
        }
        disabled={!data || !review || route.isFetching}
        onClick={open}
      />
      {context && (
        <Ask
          target={target}
          context={context}
          stale={review?.binding !== context.review.binding}
          close={() => set(null)}
        />
      )}
    </>
  );
}

function Ask({
  target,
  context,
  stale,
  close,
}: {
  target: PageQuestionTarget;
  context: Context;
  stale: boolean;
  close: () => void;
}) {
  const [text, set] = useState("");
  const [include, share] = useState(false);
  const ask = useAction("dashboards.page_ask", { quiet: true });
  const [key, rekey] = useState(() => crypto.randomUUID());
  const { review, figures, checked } = context;
  const changed = () => {
    ask.reset();
    rekey(crypto.randomUUID());
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Ask about this page")}
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          <Button
            kind="primary"
            busy={ask.isPending}
            disabled={stale || !text.trim() || ask.isSuccess}
            onClick={() =>
              ask.mutate({
                target,
                binding: review.binding,
                key,
                question: text.trim(),
                figures: include ? figures : null,
              })
            }
          >
            {t("Ask")}
          </Button>
        </>
      }
    >
      {stale ? (
        <p role="alert">{t("Access or the chat changed. Reopen the page before asking.")}</p>
      ) : (
        <div className="space-y-3 wrap-anywhere">
          <p className="font-medium">{review.page_title}</p>
          <p className="text-sm text-fg2">
            {review.conversation_id
              ? review.group
                ? t(
                    "{agent} will use the history of the group chat “{chat}”. Everyone there may see your question, any figures you include and the reply.",
                    { agent: review.agent, chat: review.chat ?? "" },
                  )
                : t("{agent} will use the history of the original private chat “{chat}” and reply there.", {
                    agent: review.agent,
                    chat: review.chat ?? "",
                  })
              : t("{agent} will answer separately, without chat history.", { agent: review.agent })}{" "}
            {t("The agent gets your question and the page title. It cannot use tools.")}
          </p>
          {review.conversation_id && (
            <Link
              className="text-sm text-link hover:underline"
              to={"/chat/" + encodeURIComponent(review.conversation_id)}
            >
              {t("Open original chat")}
            </Link>
          )}
          {figures && (
            <div className="space-y-2">
              <p className="text-sm text-fg2">
                {t("Figures for this question")} · <Time clock at={checked} />
              </p>
              <pre className="max-h-40 overflow-auto whitespace-pre-wrap rounded-md bg-wash p-2 text-sm">
                {figures}
              </pre>
              <Checkbox
                checked={include}
                disabled={ask.isPending}
                label={t("Include the figures shown above")}
                onChange={(on) => {
                  share(on);
                  changed();
                }}
              />
            </div>
          )}
          <Field label={t("Your question")}>
            <Textarea
              rows={2}
              autoFocus
              maxLength={2000}
              value={text}
              readOnly={ask.isPending}
              onChange={(e) => {
                set(e.target.value);
                changed();
              }}
            />
          </Field>
          {ask.error && <ErrorNote error={ask.error} />}
          {ask.data && (
            <p role="status" className="whitespace-pre-wrap">
              {ask.data.text || t("No answer was returned.")}
            </p>
          )}
        </div>
      )}
    </Dialog>
  );
}
