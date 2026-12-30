import { ArrowLeft, ArrowRight, LockKeyhole, RotateCw, ZoomIn, ZoomOut } from "lucide-react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import type { PrivateAction, PrivateFrame, PrivateOpen, PrivateTab, Profile } from "@/contracts";
import {
  asError,
  type EngineError,
  useCall,
  useCurrentServer,
  useEngine,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, Input, Waiting, cx } from "@/kit";
import { useOwner } from "@/shell/role";
import { BrowserContacts, SavedSignins } from "./saved-signins";
import { signinOrigin, type ContactFillResult } from "./saved-signins-session";

// Do not put the URL, control input, pictures or tab handle in query, mutation,
// navigation or browser storage. A new connection must never resume the tab.
export function usePrivateTab(close: () => void, allowed = true) {
  const leave = useEffectEvent(close);
  const host = window.__CHAUSAR__;
  const server = useCurrentServer();
  const here = host ? host.url === server.url && host.token === server.token : server.url === location.origin;
  const local = here && ["127.0.0.1", "localhost", "[::1]"].includes(new URL(server.url).hostname);
  const owner = useOwner();
  const ws = useWorkspace();
  const compatible = useHasAll([
    "browser.private_open",
    "browser.private_frame",
    "browser.private_act",
    "browser.private_close",
  ]);
  const canOffer = allowed && owner && local && compatible && ws.state === "active";
  const info = useOp("browser.status", {}, { enabled: !!canOffer });
  const status = useStatus();
  const engine = useEngine();
  const call = useCall();
  const available = canOffer && status.state === "online" && info.data?.private_available === true;
  const [busy, setBusy] = useState(false);
  const [session, setSession] = useState<{ tab: PrivateTab; network: boolean }>();
  const [error, fail] = useState<EngineError>();
  const token = useRef<AbortController | null>(null);
  const current = useRef<PrivateTab | null>(null);

  useEffect(() => {
    if (!available && (session || busy)) leave();
  }, [available, session, busy]);

  useEffect(() => {
    function end() {
      token.current?.abort();
      token.current = null;
      const old = current.current;
      current.current = null;
      if (old && engine.getStatus() === status) void call("browser.private_close", old).catch(() => {});
    }
    function hide(e: Event) {
      if (
        (e.type === "pagehide" || document.visibilityState !== "visible") &&
        (current.current || token.current)
      ) {
        end();
        setSession(undefined);
        setBusy(false);
        leave();
      }
    }
    window.addEventListener("pagehide", hide);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("pagehide", hide);
      document.removeEventListener("visibilitychange", hide);
      end();
    };
  }, [call, status, engine, available]);

  async function start(request: PrivateOpen, network: boolean) {
    if (!available || token.current || current.current || document.visibilityState !== "visible") return;
    const pending = new AbortController();
    token.current = pending;
    fail(undefined);
    setBusy(true);
    try {
      const tab = await call("browser.private_open", request, pending.signal);
      if (pending.signal.aborted || engine.getStatus() !== status) {
        if (engine.getStatus() === status) void call("browser.private_close", tab).catch(() => {});
        return;
      }
      current.current = tab;
      setSession({ tab, network });
    } catch (e) {
      if (!pending.signal.aborted) fail(asError(e));
    } finally {
      if (token.current === pending) {
        token.current = null;
        setBusy(false);
      }
    }
  }
  return { available, start, busy, error, session, clear: () => fail(undefined) };
}

export function PrivateViewer({
  tab,
  network,
  contactProfile,
  close,
  returnTo,
}: {
  tab: PrivateTab;
  network: boolean;
  contactProfile?: Pick<Profile, "id" | "kind">;
  close: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const call = useCall();
  const [frame, show] = useState<PrivateFrame | null>(null);
  const [typed, edit] = useState<string | null>(null);
  const [failure, fail] = useState<EngineError>();
  const [actionError, warn] = useState<EngineError>();
  const [zoomed, zoom] = useState(false);
  const queue = useRef(Promise.resolve());
  const closed = useRef(false);
  const activity = useRef(0);
  const image = useRef<HTMLImageElement>(null);
  const version = useRef(0);

  useEffect(() => {
    let mounted = true;
    closed.current = false;
    activity.current = Date.now();
    let timer: number | undefined;
    async function read() {
      const seen = version.current;
      try {
        const picture = await call("browser.private_frame", tab);
        if (!mounted || closed.current) return;
        if (seen === version.current) show(picture);
        timer = window.setTimeout(() => void read(), Date.now() - activity.current < 5000 ? 180 : 800);
      } catch (e) {
        if (mounted && !closed.current) {
          closed.current = true;
          show(null);
          fail(asError(e));
        }
      }
    }
    void read();
    return () => {
      mounted = false;
      closed.current = true;
      window.clearTimeout(timer);
    };
  }, [tab, call]);

  function act(action: PrivateAction) {
    if (closed.current) return;
    activity.current = Date.now();
    if (action.kind !== "input") {
      version.current++;
      show(null);
      edit(null);
    }
    // Preserve key and pointer order, and never retry input after a lost reply.
    const epoch = version.current;
    queue.current = queue.current.then(async () => {
      if (closed.current || epoch !== version.current) return;
      try {
        await call("browser.private_act", { ...tab, action });
        if (!closed.current) warn(undefined);
      } catch (e) {
        if (!closed.current) {
          version.current++;
          warn(asError(e));
        }
      }
    });
  }

  function fillContact(fill: () => Promise<ContactFillResult>): Promise<ContactFillResult> {
    const epoch = version.current;
    const result = queue.current.then(() => {
      if (closed.current || epoch !== version.current || document.hidden || !document.hasFocus())
        return "cancelled" as const;
      activity.current = Date.now();
      return fill();
    });
    queue.current = result.then(
      () => {},
      () => {},
    );
    return result;
  }

  const contactOrigin = frame && signinOrigin(new URL(frame.url).origin);

  function send(event: unknown) {
    if (frame) act({ kind: "input", document: frame.document, event });
  }
  function point(e: MouseEvent<HTMLImageElement>) {
    const r = e.currentTarget.getBoundingClientRect();
    return {
      x: Math.floor(((e.clientX - r.left) * frame!.width) / r.width),
      y: Math.floor(((e.clientY - r.top) * frame!.height) / r.height),
    };
  }
  function key(e: KeyboardEvent) {
    if (
      e.metaKey ||
      e.altKey ||
      e.ctrlKey ||
      e.key === "Tab" ||
      e.key === "Escape" ||
      e.nativeEvent.isComposing
    )
      return;
    e.preventDefault();
    e.stopPropagation();
    const down = e.type === "keydown";
    send({
      kind: "key",
      type: down ? "keyDown" : "keyUp",
      key: e.key,
      code: e.code,
      vk: e.keyCode,
      modifiers: e.shiftKey ? 8 : 0,
      text:
        down && (e.key.length === 1 || e.key === "Enter") ? (e.key === "Enter" ? "\r" : e.key) : undefined,
    });
  }
  return (
    <Dialog
      open
      title={t("Private tab")}
      width="lg"
      returnTo={returnTo}
      about={
        <span className="flex items-center gap-1.5 text-sm">
          <LockKeyhole size={14} aria-hidden />
          {network ? t("Company network · No saved sign-ins") : t("No saved sign-ins or history")}
        </span>
      }
      onOpenChange={(open) => {
        if (!open) close();
      }}
      actions={
        <>
          <span className="mr-auto max-w-sm self-center text-xs text-fg2">
            {t("Ends when you leave this view or after 15 idle minutes.")}
          </span>
          <Button onClick={close}>{t("Close private tab")}</Button>
        </>
      }
    >
      <form
        className="mb-3 flex items-center gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          if (typed?.trim() && !failure) act({ kind: "navigate", url: typed.trim() });
        }}
      >
        <IconButton
          size="sm"
          label={t("Back")}
          icon={ArrowLeft}
          disabled={!frame}
          onClick={() => act({ kind: "back" })}
        />
        <IconButton
          size="sm"
          label={t("Forward")}
          icon={ArrowRight}
          disabled={!frame}
          onClick={() => act({ kind: "forward" })}
        />
        <IconButton
          size="sm"
          label={t("Reload")}
          icon={RotateCw}
          disabled={!frame}
          onClick={() => act({ kind: "reload" })}
        />
        <div className="min-w-0 grow">
          <Input
            aria-label={t("Address")}
            value={typed ?? frame?.url ?? ""}
            onFocus={(e) => e.currentTarget.select()}
            onBlur={() => edit(null)}
            disabled={!!failure}
            autoComplete="off"
            spellCheck={false}
            dir="ltr"
            onChange={(e) => edit(e.target.value)}
          />
        </div>
        <IconButton
          size="sm"
          label={zoomed ? t("Fit page") : t("Actual size")}
          icon={zoomed ? ZoomOut : ZoomIn}
          onClick={() => zoom(!zoomed)}
        />
      </form>
      {actionError && <ErrorNote className="mb-2" error={actionError} />}
      {failure ? (
        <ErrorNote error={failure} />
      ) : frame ? (
        <div
          className="overflow-auto rounded-lg border border-line bg-inner"
          style={{ maxHeight: "max(160px, calc(80dvh - 14.5rem))" }}
        >
          <img
            alt={t("Private page")}
            ref={image}
            tabIndex={0}
            draggable={false}
            className={cx("mx-auto block select-none", zoomed && "max-w-none")}
            style={
              zoomed
                ? { width: frame.width }
                : { maxWidth: "100%", maxHeight: "max(158px, calc(80dvh - 14.75rem))", width: "auto" }
            }
            src={"data:image/jpeg;base64," + frame.data}
            onMouseDown={(e) => {
              if (e.button !== 0) return;
              image.current?.focus({ preventScroll: true });
              send({
                kind: "mouse",
                type: "mousePressed",
                ...point(e),
                button: "left",
                clicks: e.detail,
                buttons: e.buttons,
              });
            }}
            onMouseUp={(e) => {
              if (e.button !== 0) return;
              send({
                kind: "mouse",
                type: "mouseReleased",
                ...point(e),
                button: "left",
                clicks: e.detail,
                buttons: e.buttons,
              });
            }}
            onWheel={(e) => send({ kind: "wheel", ...point(e), dx: e.deltaX, dy: e.deltaY })}
            onKeyDown={key}
            onKeyUp={key}
            onPaste={(e) => {
              e.preventDefault();
              send({ kind: "text", text: e.clipboardData.getData("text") });
            }}
          />
        </div>
      ) : (
        <Waiting />
      )}
      {frame && contactProfile && contactOrigin && !failure && (
        <div className="mt-3 grid gap-2">
          <SavedSignins
            profile={contactProfile}
            page={{ tab: tab.tab, document: frame.document, origin: contactOrigin, run: fillContact }}
          />
          <BrowserContacts
            profile={contactProfile}
            page={{ tab: tab.tab, document: frame.document, origin: contactOrigin, run: fillContact }}
          />
        </div>
      )}
    </Dialog>
  );
}
