import { useEffect, useRef, useState } from "react";
import { createPortal, flushSync } from "react-dom";
import {
  asError,
  useAction,
  useCall,
  useChosenWorkspace,
  useCurrentServer,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { cleanName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Section, Select, Status } from "@/kit";
import { useOpenApps } from "./access";
import { useComputerSessions } from "./session";

export type Handoff = {
  available: boolean;
  can_request: boolean;
  request: Request | null;
};

type Request = {
  id: string;
  workspace_id: string;
  device_id: string;
  device_name: string;
  active: boolean;
  remaining_ms: number;
  pid: number | null;
  window: string | null;
  next: number | null;
};

type Reviewed = { review: string; window: string };
type Id = { id: string };
type Direction = "up" | "down";
type HandoffOps = {
  "computer.handoff_request": [Record<string, never>, { ok: boolean }];
  "computer.handoff_review": [Id & { pid: number; window: number }, Reviewed];
  "computer.handoff_allow": [Id & { review: string }, { ok: boolean }];
  "computer.handoff_attend": [Id, { ok: boolean }];
  "computer.handoff_end": [Id, { ok: boolean }];
  "computer.handoff_scroll": [Id & { next: number; direction: Direction }, { ok: boolean }];
};

const useHandoffCall = () =>
  useCall() as unknown as <N extends keyof HandoffOps>(
    name: N,
    input: HandoffOps[N][0],
    signal?: AbortSignal,
  ) => Promise<HandoffOps[N][1]>;

export function WindowHandoff() {
  const sessions = useComputerSessions();
  const { id: workspace } = useWorkspace();
  const server = useCurrentServer();
  const online = useStatus().state === "online" && !sessions.isError;
  const [, choose] = useChosenWorkspace();
  const handoff = sessions.data?.handoff;
  const host = sessions.data?.view_role === "host";
  if (!handoff?.available) return null;
  const request = handoff.request;
  return (
    <Section title={t("Window control handoff")}>
      {host && request && request.workspace_id !== workspace ? (
        <Button onClick={() => choose(request.workspace_id)}>{t("Review in the task workspace")}</Button>
      ) : (
        <HandoffPanel
          key={JSON.stringify([server.id, workspace])}
          host={host}
          online={online}
          handoff={handoff}
        />
      )}
    </Section>
  );
}

function HandoffPanel({ host, online, handoff }: { host: boolean; online: boolean; handoff: Handoff }) {
  const { request, can_request: canRequest } = handoff;
  const { refetch } = useComputerSessions();
  const call = useHandoffCall();
  const stop = useAction("computer.stop");
  const flight = useRef<AbortController | null>(null);
  const [attending, setAttending] = useState(false);
  const [message, setMessage] = useState<ReturnType<typeof asError>>();
  const [scrolling, setScrolling] = useState(false);
  const locallyAttending = attending && online;
  const id = request?.id;
  const heartbeat = locallyAttending && !!id && (!host || request?.active);

  useEffect(() => {
    const timer = window.setInterval(() => void refetch(), 1000);
    return () => window.clearInterval(timer);
  }, [refetch]);

  useEffect(() => {
    const abort = () => flight.current?.abort();
    window.addEventListener("blur", abort);
    window.addEventListener("pagehide", abort);
    document.addEventListener("visibilitychange", abort);
    return () => {
      abort();
      window.removeEventListener("blur", abort);
      window.removeEventListener("pagehide", abort);
      document.removeEventListener("visibilitychange", abort);
    };
  }, [call]);

  useEffect(() => {
    if (!online) flight.current?.abort();
  }, [online]);

  useEffect(() => {
    const current = flight.current;
    if (!heartbeat || !id || !current) return;
    const requestId = id;
    let timer: number;
    async function attend() {
      if (!current || current.signal.aborted) return;
      if (document.hidden || !document.hasFocus()) {
        current.abort();
        return;
      }
      try {
        await call("computer.handoff_attend", { id: requestId }, current.signal);
        if (!current.signal.aborted) timer = window.setTimeout(attend, 800);
      } catch {
        current.abort();
        void refetch();
      }
    }
    void attend();
    return () => window.clearTimeout(timer);
  }, [id, heartbeat, call, refetch]);

  async function begin(review?: Reviewed) {
    if (!online || flight.current || document.hidden || !document.hasFocus()) return;
    if (host && (!id || !review)) return;
    const current = new AbortController();
    flight.current = current;
    flushSync(() => setAttending(true));
    setMessage(undefined);
    try {
      if (host && id && review) {
        await call("computer.handoff_allow", { id, review: review.review }, current.signal);
      } else {
        await call("computer.handoff_request", {}, current.signal);
      }
    } catch (error) {
      if (!current.signal.aborted) setMessage(asError(error));
    } finally {
      flight.current = null;
      setAttending(false);
      void refetch();
    }
  }

  async function end() {
    const current = flight.current;
    try {
      if (id) await call("computer.handoff_end", { id });
    } catch (error) {
      setMessage(asError(error));
    } finally {
      current?.abort();
      void refetch();
    }
  }

  async function scroll(direction: Direction) {
    const current = flight.current;
    if (!request?.next || !current || current.signal.aborted || !online || scrolling) return;
    setScrolling(true);
    try {
      await call(
        "computer.handoff_scroll",
        { id: request.id, next: request.next, direction },
        current.signal,
      );
    } catch (error) {
      if (!current.signal.aborted) setMessage(asError(error));
      current.abort();
    } finally {
      await refetch();
      setScrolling(false);
    }
  }

  return (
    <div className="space-y-3 text-sm">
      {host &&
        locallyAttending &&
        request &&
        createPortal(
          <div className="fixed inset-x-0 bottom-0 z-50 flex flex-wrap items-center gap-3 border-t border-line bg-inner p-3 shadow-lg">
            <Status tone="working">
              {request.active ? t("Window control is active") : t("Starting window control")}
            </Status>
            <span className="min-w-0 flex-1 break-words">
              <bdi>{cleanName(request.device_name)}</bdi>
              {request.window && (
                <>
                  {" "}
                  · <bdi>{cleanText(request.window)}</bdi>
                </>
              )}
            </span>
            <Button kind="danger" size="sm" busy={stop.isPending} onClick={() => stop.mutate({})}>
              {t("Stop now")}
            </Button>
          </div>,
          document.body,
        )}
      {message && <ErrorNote error={message} />}
      {request ? (
        <>
          <div className="flex flex-wrap items-center gap-3">
            <Status tone={request.active ? "working" : "needs"}>
              {request.active
                ? t("Window control is active")
                : host && locallyAttending
                  ? t("Starting window control")
                  : t("Window control requested")}
            </Status>
            <span className="min-w-0 break-words">
              <bdi>{cleanName(request.device_name)}</bdi>
            </span>
            <span className="break-all font-mono text-xs text-fg2">{request.device_id}</span>
            <span className="text-fg2">
              {t("Expires in {seconds} seconds", { seconds: String(Math.ceil(request.remaining_ms / 1000)) })}
            </span>
            {host && (request.active || locallyAttending) ? (
              <Button kind="danger" size="sm" busy={stop.isPending} onClick={() => stop.mutate({})}>
                {t("Stop now")}
              </Button>
            ) : (
              <Button kind="danger" size="sm" disabled={!online} onClick={() => void end()}>
                {host ? t("Decline") : request.active ? t("Give up control") : t("Cancel request")}
              </Button>
            )}
          </div>
          {request.active ? (
            host ? (
              <>
                <p className="break-words font-medium">
                  <bdi>{cleanText(request.window)}</bdi>
                </p>
                <p>{t("The agent is paused. Choose Hand back when you want it to continue.")}</p>
              </>
            ) : (
              <div className="flex flex-wrap gap-2">
                <Button disabled={!locallyAttending || scrolling} onClick={() => void scroll("up")}>
                  {t("Scroll up")}
                </Button>
                <Button disabled={!locallyAttending || scrolling} onClick={() => void scroll("down")}>
                  {t("Scroll down")}
                </Button>
              </div>
            )
          ) : host ? (
            <ReviewWindow
              key={request.id}
              id={request.id}
              pid={request.pid}
              disabled={!online || attending}
              onAllow={begin}
            />
          ) : (
            <p>{t("The person at the computer needs to allow control.")}</p>
          )}
        </>
      ) : !host ? (
        <>
          <p>{t("Ask to scroll one window during a private computer task.")}</p>
          <Button disabled={!online || !canRequest || attending} onClick={() => void begin()}>
            {t("Request window control")}
          </Button>
        </>
      ) : (
        <p>{t("A paired owner can ask to scroll one window during a private computer task.")}</p>
      )}
    </div>
  );
}

function ReviewWindow({
  id,
  pid,
  disabled,
  onAllow,
}: {
  id: string;
  pid: number | null;
  disabled: boolean;
  onAllow: (review: Reviewed) => Promise<void>;
}) {
  const call = useHandoffCall();
  const apps = useOpenApps();
  const windows = useOp("computer.windows", {}, { topics: ["computer_apps"] });
  const [selected, select] = useState<string | null>(null);
  const [review, setReview] = useState<Reviewed>();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<ReturnType<typeof asError>>();
  const options = (windows.data ?? []).flatMap((w) => {
    const app = apps.data?.find((a) => a.pid === w.pid && a.allowed && !a.blocked);
    if (w.pid !== pid || !app || !w.title) return [];
    return [
      { value: JSON.stringify([w.pid, w.id]), label: cleanName(app.name) + " · " + cleanText(w.title), w },
    ];
  });
  const chosen = options.find((o) => o.value === selected);

  async function inspect() {
    if (!chosen || busy) return;
    setBusy(true);
    setMessage(undefined);
    setReview(undefined);
    try {
      setReview(await call("computer.handoff_review", { id, pid: chosen.w.pid, window: chosen.w.id }));
    } catch (error) {
      setMessage(asError(error));
    } finally {
      setBusy(false);
    }
  }

  const problem = message ?? apps.error ?? windows.error;
  return (
    <>
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("Window to control")}>
          <Select
            value={chosen?.value ?? null}
            options={options}
            disabled={disabled || busy || options.length === 0}
            onChange={(value) => {
              select(value);
              setReview(undefined);
            }}
          />
        </Field>
        <Button
          kind="plain"
          disabled={disabled || busy}
          onClick={() => {
            setReview(undefined);
            void windows.refetch();
            void apps.refetch();
          }}
        >
          {t("Refresh windows")}
        </Button>
        <Button disabled={disabled || !chosen} busy={busy} onClick={() => void inspect()}>
          {t("Review window")}
        </Button>
      </div>
      {problem && <ErrorNote error={problem} />}
      {review && chosen && (
        <div className="space-y-2">
          <p className="break-words font-medium">
            <bdi>{cleanText(review.window)}</bdi>
          </p>
          <p>
            {t(
              "Allow this device to scroll this window for up to 15 seconds. The agent pauses until you hand back.",
            )}
          </p>
          <p>{t("Picture sharing needs its own approval. Leaving this screen ends the handoff.")}</p>
          <Button disabled={disabled || busy} onClick={() => void onAllow(review)}>
            {t("Allow window control")}
          </Button>
        </div>
      )}
    </>
  );
}
