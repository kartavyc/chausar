import { reportOf } from "./report-data";
import { ReportView } from "./report-view";
import { useBoardData } from "./board-data";
import { ArrowLeft, ArrowRight, Maximize2, MessageCircleQuestion, RefreshCw, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Dashboard, Page, Widget as Card } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Textarea, Time, money } from "@/kit";
import { useMay } from "@/shell/role";
import { shape } from "./shape";
import { isPin } from "./pinned";
import { Widget } from "./widget";

export function Present({ d, start }: { d: Dashboard; start: Page }) {
  const [show, setShow] = useState(false);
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
  const data = useBoardData(d, page, live);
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
            {data.dataUpdatedAt > 0 && !reportOf(page) && (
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
        <div key={page.id} className="min-h-0 flex-1 overflow-auto p-6 narrow:p-3">
          {data.error && <ErrorNote error={data.error} onRetry={() => void data.refetch()} />}
          {!data.error &&
            (reportOf(page) ? (
              <ReportView d={d} page={page} data={data.data} presenting />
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
            ))}
        </div>
      </div>
    </dialog>
  );
}

// Send only the figures the page presents. Omit source records, keys, notes and customer lists.
function figures(w: Card, input: unknown) {
  if (isPin(w) || w.kind === "records") return null;
  const op =
    w.query && typeof w.query === "object" && "op" in w.query && typeof w.query.op === "string"
      ? w.query.op
      : undefined;
  const s = shape(w.kind, input, w.options, op);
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

type Context = { title: string; page: string; checked: string; figures: { title: string; value: unknown }[] };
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
  const may = useMay("agents.ask");
  const available = useHas("agents.ask");
  if (!may || !available) return null;
  const open = () => {
    const items = (page.widgets ?? [])
      .map((w) => ({ title: w.title, value: figures(w, data?.[w.id ?? ""]) }))
      .filter((row) => row.value != null);
    set({ title: d.title, page: page.title, checked: new Date(at).toISOString(), figures: items });
  };
  return (
    <>
      <IconButton
        icon={MessageCircleQuestion}
        label={t("Ask about this page")}
        disabled={!data}
        onClick={open}
      />
      {context && <Ask id={d.id} context={context} close={() => set(null)} />}
    </>
  );
}

function Ask({ id, context, close }: { id: string; context: Context; close: () => void }) {
  const [text, set] = useState("");
  const ask = useAction("agents.ask", { quiet: true });
  const [key, rekey] = useState(() => crypto.randomUUID());
  const available = context.figures.length > 0;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Ask about this page")}
      about={t("Your AI gets the question, titles and figures shown below. It cannot change the dashboard.")}
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          <Button
            kind="primary"
            busy={ask.isPending}
            disabled={!available || !text.trim() || ask.isSuccess}
            onClick={() => {
              ask.mutate({
                key,
                about: { type: "dashboard", id },
                prompt: text.trim(),
                title: t("Ask about this page"),
                context,
                tools: [],
              });
            }}
          >
            {t("Ask")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {context.page} · <Time clock at={Date.parse(context.checked)} />
        </p>
        {available ? (
          <details>
            <summary className="cursor-pointer">{t("Figures for this question")}</summary>
            <pre className="max-h-48 overflow-auto whitespace-pre-wrap wrap-anywhere rounded-md bg-wash p-2 text-sm">
              {JSON.stringify(context.figures, null, 2)}
            </pre>
          </details>
        ) : (
          <p>{t("No figures to ask about on this page.")}</p>
        )}
        <Field label={t("Your question")}>
          <Textarea
            rows={2}
            autoFocus
            value={text}
            readOnly={ask.isPending}
            onChange={(e) => {
              set(e.target.value);
              ask.reset();
              rekey(crypto.randomUUID());
            }}
          />
        </Field>
        {ask.error && <ErrorNote error={ask.error} />}
        {ask.data && (
          <p role="status" className="whitespace-pre-wrap wrap-anywhere">
            {ask.data.text || t("No answer was returned.")}
          </p>
        )}
      </div>
    </Dialog>
  );
}
