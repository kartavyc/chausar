import { useEffect, useRef, useState } from "react";
import { Eye, RefreshCw } from "lucide-react";
import {
  asError,
  useAction,
  useCall,
  useChosenWorkspace,
  useCurrentServer,
  useEngine,
  useOp,
  useStatus,
  useWorkspace,
  type EngineError,
  type Output,
} from "@/engine";
import { cleanName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, IconButton, Section, Select, Status } from "@/kit";
import { useLiveView, viewLabel } from "./live";
import { useOpenApps } from "./access";
import { useComputerSessions } from "./session";
import { said } from "@/i18n/said";
import { TeamDetails, TeamNote, TeamRequest, type Sharing, type View } from "./team-view";

const requestOf = ({ id, turn }: View) => ({ id, turn });

export function WindowSharing() {
  const sessions = useComputerSessions();
  const sharing: Sharing | undefined = sessions.data;
  const role = sharing?.view_role;
  const view = sessions.data?.view;
  const ws = useWorkspace();
  const server = useCurrentServer();
  const [, choose] = useChosenWorkspace();
  // The end event can remove the picture before view_end returns. The note
  // may still open here, never after navigating away or changing workspace.
  const page = JSON.stringify([server.id, ws.id]);
  const mounted = useRef("");
  useEffect(() => {
    mounted.current = page;
    return () => {
      mounted.current = "";
    };
  }, [page]);
  const online = useStatus().state === "online";
  const engine = useEngine();
  const [ended, setEnded] = useState<{ id: string; ws: string; reason: string }>();
  useEffect(() => {
    if (!view) return;
    return engine.onEvent((event) => {
      if (event.topic !== "computer_views" || event.workspace_id !== ws.id || event.entity_id !== view.id)
        return;
      const change = event.data as { to?: string; reason?: string } | null;
      if (change?.to === "ended") setEnded({ id: view.id, ws: ws.id, reason: change.reason ?? "" });
    });
  }, [engine, view, ws.id]);
  const request = useAction("computer.view_request");
  const all = useAction("computer.stop_all");
  if (!role) return null;
  const reason =
    !view && sharing?.last_view_end
      ? sharing.last_view_end
      : ended?.ws === ws.id && (!view || ended.id === view.id)
        ? ended.reason
        : undefined;
  const problem = sharing?.window_problem;
  const disabled = !online || sessions.isError || !!problem;
  const host = role === "host";
  const available = sessions.data?.live_view_available;
  const live = view?.state === "live_waiting" || view?.state === "live";
  return (
    <Section title={host ? t("Window sharing") : t("View a window")}>
      <div className="space-y-3 text-sm">
        {!host && (
          <p className="break-words font-medium">
            {new URL(server.url).host} · {ws.name}
          </p>
        )}
        {role === "unavailable" ? (
          <p>{t("Use a paired owner device over a direct local or secure connection.")}</p>
        ) : (
          <>
            <p className="text-fg2">
              {live
                ? t("Live view shares one window for up to 15 seconds. The other device can only watch.")
                : host
                  ? t(
                      "A paired owner can ask for a picture of one allowed window. You choose the window and approve each picture here.",
                    )
                  : t(
                      "The person at the computer running Chausar chooses a window and approves each picture.",
                    )}
            </p>
            {!host && (
              <p className="text-fg2">
                {t(
                  "To use computer controls, open Chausar on the computer you want to control. A server connection uses the server’s desktop, when it has one.",
                )}
              </p>
            )}
            {problem && (!view || view.workspace_id === ws.id) && (
              <div className="flex flex-wrap items-center gap-2">
                <p role="status">{said(problem)}</p>
                <Button
                  kind="plain"
                  size="sm"
                  disabled={!online || sessions.isFetching}
                  onClick={() => void sessions.refetch()}
                >
                  {t("Check permissions again")}
                </Button>
              </div>
            )}
            {!problem && !available && !view && (
              <p className="text-fg2">{t("Live view is unavailable here. Each picture needs approval.")}</p>
            )}
            {host && !view && (
              <p className="text-fg2">
                {t(
                  "Only use a device you trust with full owner access. Pairing gives it more than window viewing.",
                )}
              </p>
            )}
            {reason && (
              <p role="status">
                {reason === "denied"
                  ? t("Window request declined")
                  : reason === "expired"
                    ? t("Window sharing expired")
                    : t("Window sharing stopped")}
              </p>
            )}
            {view && view.workspace_id !== ws.id ? (
              <div className="flex flex-wrap items-center gap-2">
                <Status tone="needs">{viewLabel(view.state)}</Status>
                <Button size="sm" onClick={() => choose(view.workspace_id)}>
                  {t("Manage in {workspace}", { workspace: view.workspace })}
                </Button>
                <Button kind="danger" size="sm" busy={all.isPending} onClick={() => all.mutate({})}>
                  {t("Stop computer control in every workspace")}
                </Button>
              </div>
            ) : view && ended?.id !== view.id && online && !sessions.isError ? (
              <Session
                key={JSON.stringify([server.id, ws.id, view.id, view.turn])}
                view={view}
                host={host}
                blocked={!!problem}
                onSamePage={() => mounted.current === page}
                until={sessions.dataUpdatedAt + view.remaining_ms}
              />
            ) : !host && !view ? (
              <div className="flex flex-wrap gap-2">
                <Button
                  icon={Eye}
                  disabled={disabled}
                  busy={request.isPending}
                  onClick={() => {
                    setEnded(undefined);
                    request.mutate({});
                  }}
                >
                  {t("Request a picture")}
                </Button>
                {available && (
                  <Button
                    kind="plain"
                    disabled={disabled || request.isPending}
                    onClick={() => {
                      setEnded(undefined);
                      request.mutate({ live: true });
                    }}
                  >
                    {t("Request a 15-second live view")}
                  </Button>
                )}
              </div>
            ) : null}
            {role === "viewer" && !view && sharing?.team_view_available && (
              <TeamRequest key={ws.id} disabled={disabled || request.isPending} />
            )}
          </>
        )}
      </div>
    </Section>
  );
}

function Session({
  view,
  host,
  until,
  blocked,
  onSamePage,
}: {
  view: View;
  host: boolean;
  until: number;
  blocked: boolean;
  onSamePage: () => boolean;
}) {
  const end = useAction("computer.view_end");
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, []);
  const remaining = Math.ceil((until - now) / 1000);
  const live = useLiveView(view, host);
  const waiting = view.state === "waiting" || view.state === "live_waiting";
  const streaming = view.state === "live" || view.state === "live_waiting";
  useEffect(() => {
    if (remaining <= 0) live.stop.current?.();
  }, [remaining, live.stop]);
  if (remaining <= 0) return <p>{t("Window sharing expired")}</p>;
  return (
    <div className="space-y-3 rounded-xl border border-line bg-inner p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Status tone={waiting ? "needs" : "working"}>{viewLabel(view.state)}</Status>
        <Button
          size="sm"
          kind="danger"
          busy={end.isPending}
          onClick={() => (live.active ? live.stop.current?.() : end.mutate({ id: view.id }))}
        >
          {waiting && !live.active ? (host ? t("Decline") : t("Cancel request")) : t("Stop sharing")}
        </Button>
      </div>
      <div>
        <p className="break-words font-medium">
          {t("Paired device")} · <bdi>{cleanName(view.device_name)}</bdi>
        </p>
        <p className="break-all font-mono text-xs text-fg2">{view.device_id}</p>
        {host && waiting && (
          <p className="text-fg2">{t("Check that this ID matches the requesting device.")}</p>
        )}
      </div>
      {view.team && <TeamDetails review={view.team} />}
      {host && view.reviewed_window && (
        <p className="break-words font-medium">
          <bdi>{cleanText(view.reviewed_window)}</bdi>
        </p>
      )}
      <p className="text-fg2">
        {t("Expires in {seconds} seconds", { seconds: String(remaining) })}{" "}
        {view.team
          ? waiting
            ? t("The host has 30 seconds to decide.")
            : null
          : streaming
            ? t("Leaving this screen stops live view.")
            : t("Five minutes maximum. One minute without activity ends sharing.")}
      </p>
      {live.content}
      {live.active || blocked ? null : view.state === "live" ? (
        host ? (
          <p>{t("Live view cannot resume. Stop sharing and request it again.")}</p>
        ) : (
          <Button onClick={() => live.start()}>{t("Watch live")}</Button>
        )
      ) : host ? (
        waiting ? (
          <Review view={view} start={live.start} />
        ) : (
          <p role="status">
            {view.state === "ready"
              ? t("One approved picture is ready to view.")
              : view.team
                ? t("The paired device received the picture.")
                : t("Picture viewed. Another picture needs your approval.")}
          </p>
        )
      ) : (
        <Viewer view={view} onSamePage={onSamePage} />
      )}
    </div>
  );
}

// Keep pixels only in the mounted component. Do not put them in a query,
// mutation cache, persisted store, notification or a chat.
function Review({ view, start }: { view: View; start: ReturnType<typeof useLiveView>["start"] }) {
  const live = view.state === "live_waiting";
  const call = useCall();
  const apps = useOpenApps();
  const windows = useOp("computer.windows", {}, { topics: ["computer_apps"] });
  const [selected, select] = useState<string | null>(null);
  const [picture, show] = useState<Output<"computer.view_preview">>();
  const [loaded, setLoaded] = useState<string>();
  const [error, fail] = useState<EngineError>();
  const [busy, setBusy] = useState(false);
  const allow = useAction("computer.view_allow");
  const options = (windows.data ?? []).flatMap((w) => {
    const app = apps.data?.find((a) => a.pid === w.pid && a.allowed && !a.blocked);
    return app
      ? [
          {
            value: JSON.stringify([app.key, w.pid, w.id]),
            label: cleanName(app.name) + " · " + (cleanText(w.title) || String(w.id)),
            pid: w.pid,
            window: w.id,
          },
        ]
      : [];
  });
  const chosen = options.find((o) => o.value === selected);
  const problem = error ?? apps.error ?? windows.error;
  async function preview() {
    if (!chosen || busy) return;
    setBusy(true);
    show(undefined);
    fail(undefined);
    try {
      show(
        await call("computer.view_preview", {
          request: requestOf(view),
          ...(live ? { live: true } : {}),
          pid: chosen.pid,
          window: chosen.window,
        }),
      );
    } catch (e) {
      fail(asError(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <div className="flex flex-wrap items-end gap-2">
        {options.length ? (
          <div className="min-w-0 flex-1">
            <Field label={t("Window to share")}>
              <Select
                value={chosen?.value ?? null}
                options={options}
                disabled={busy || allow.isPending}
                onChange={(v) => {
                  select(v);
                  show(undefined);
                  fail(undefined);
                }}
              />
            </Field>
          </div>
        ) : (
          <p>{t("Open an allowed app and refresh the window list.")}</p>
        )}
        <IconButton
          label={t("Refresh windows")}
          icon={RefreshCw}
          disabled={busy || allow.isPending}
          onClick={() => {
            show(undefined);
            void apps.refetch();
            void windows.refetch();
          }}
        />
        {chosen && (
          <Button busy={busy} disabled={allow.isPending} onClick={preview}>
            {t("Preview here")}
          </Button>
        )}
      </div>
      {problem && <ErrorNote error={problem} />}
      {picture && chosen && (
        <>
          <img
            key={picture.preview}
            onLoad={() => setLoaded(picture.preview)}
            onError={() => setLoaded(undefined)}
            src={"data:image/png;base64," + picture.base64}
            alt={t("Private window preview")}
            className="w-full rounded border border-line"
          />
          {live ? (
            <>
              <p className="break-words font-medium">
                <bdi>{cleanText(picture.live_window)}</bdi> · <bdi>{cleanName(view.device_name)}</bdi> ·{" "}
                {view.device_id}
              </p>
              <p>
                {t(
                  "This device can keep up to one picture per second for 15 seconds without further review. Password fields are masked. Other private information may appear.",
                )}
              </p>
              <Button
                kind="primary"
                disabled={loaded !== picture.preview || !picture.live_window}
                onClick={() => start(picture.preview, picture.live_window)}
              >
                {t("Share live for 15 seconds")}
              </Button>
            </>
          ) : (
            <>
              <p>{t("Check for private information. This device can keep a copy of this picture.")}</p>
              <Button
                kind="primary"
                disabled={loaded !== picture.preview}
                busy={allow.isPending}
                onClick={() =>
                  allow.mutate({
                    request: requestOf(view),
                    preview: picture.preview,
                    ...(view.team ? { task: view.team.task } : {}),
                  })
                }
              >
                {t("Share this picture once")}
              </Button>
            </>
          )}
        </>
      )}
    </>
  );
}

function Viewer({ view, onSamePage }: { view: View; onSamePage: () => boolean }) {
  const call = useCall();
  const request = useAction("computer.view_request");
  const [picture, show] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, fail] = useState<EngineError>();
  async function collect() {
    if (busy) return;
    setBusy(true);
    fail(undefined);
    try {
      const frame = await call("computer.view_frame", requestOf(view));
      show(frame.base64);
    } catch (e) {
      fail(asError(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      {(view.state === "waiting" || view.state === "live_waiting") && (
        <p role="status">{t("Waiting for approval on the other computer.")}</p>
      )}
      {view.state === "ready" && !picture && (
        <Button kind="primary" icon={Eye} busy={busy} onClick={collect}>
          {t("View picture")}
        </Button>
      )}
      {error && <ErrorNote error={error} />}
      {picture && (
        <img
          src={"data:image/png;base64," + picture}
          alt={t("Shared window picture")}
          className="w-full rounded border border-line"
        />
      )}
      {view.state === "viewed" && view.team && picture && (
        <TeamNote id={view.id} review={view.team} onSamePage={onSamePage} />
      )}
      {view.state === "viewed" && !view.team && (
        <Button
          icon={RefreshCw}
          busy={request.isPending}
          onClick={() => request.mutate({ previous: requestOf(view) })}
        >
          {t("Request another picture")}
        </Button>
      )}
    </>
  );
}
