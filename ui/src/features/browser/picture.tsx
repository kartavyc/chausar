import { PictureInPicture2, X } from "lucide-react";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { Tab } from "@/contracts";
import { type Status, useCurrentServer, useEngine, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, toast } from "@/kit";
import { prefs } from "@/kit/prefs";
import { store, useStore } from "@/kit/store";
import { useLocalMacOwner } from "@/shell/desktop-menu";
import { openPanel } from "@/shell/panel";
import { privateEntry, useLiveFrame } from "./stream";

type Change =
  | { kind: "start"; hindi: boolean }
  | { kind: "update"; state: Tab["state"]; jpeg?: string }
  | { kind: "stop" };
type Native = {
  webview: { getCurrentWebview(): { label: string } };
  core: {
    invoke(name: "browser_picture", args: { server: string; session: string; change: Change }): Promise<void>;
  };
  event: {
    listen(
      name: "picture-ended",
      f: (e: { payload: { session: string; dock: boolean } }) => void,
      opts: { target: string },
    ): Promise<() => void>;
  };
};
function native() {
  const api = window.__TAURI__ as Native | undefined;
  const label = api?.webview?.getCurrentWebview().label;
  if (api?.event?.listen && api.core && label && /^main(-\d+)?$/.test(label)) return api;
}

/** Only one chosen tab. No URLs, login data, title, IDs or account details
 * are passed to the native picture. Closing it leaves the tab untouched. */
type View = { session: string; workspace: string; tab: string; profile: string; status: Status };
const current = store<{ view?: View }>(null, {});
function clear(view: View) {
  if (current.get().view === view) current.set({});
}

export function PictureButton({ tab, ready }: { tab: Tab; ready: boolean }) {
  const owner = useLocalMacOwner();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const active = useStore(current).view;
  const tabQuery = useOp("browser.tab", { tab: tab.id }, { topics: ["browser_tabs", "browser_profiles"] });
  const [confirm, setConfirm] = useState(false);
  const [opening, setOpening] = useState(false);
  const alive = useRef(true);
  const engine = useEngine();
  useLayoutEffect(() => {
    // Opening a view of another profile must not leave the earlier
    // account visible over it, even within the very same workspace.
    const other = current.get().view;
    if (other && other.profile !== tab.profile_id) clear(other);
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, [tab.profile_id]);
  if (!owner || !native() || status.state !== "online") return null;
  if (active)
    return <IconButton icon={X} label={t("Close floating picture")} onClick={() => clear(active)} />;

  async function start() {
    setOpening(true);
    try {
      const [checked, me] = await Promise.all([
        tabQuery.refetch(),
        engine.call("people.me", {}, { workspace }),
      ]);
      if (!alive.current || engine.getStatus() !== status || current.get().view) return;
      const fresh = checked.data;
      if (
        checked.error ||
        !fresh?.live ||
        fresh.id !== tab.id ||
        fresh.state === "closed" ||
        privateEntry(fresh) ||
        fresh.profile_id !== tab.profile_id ||
        me.role !== "owner" ||
        me.device_id
      )
        throw Error();
      current.set({
        view: {
          session: Array.from(crypto.getRandomValues(new Uint8Array(16)), (n) =>
            n.toString(16).padStart(2, "0"),
          ).join(""),
          workspace,
          tab: tab.id,
          profile: tab.profile_id,
          status,
        },
      });
    } catch {
      if (alive.current) toast(t("This page is no longer available to watch."));
    } finally {
      setOpening(false);
      setConfirm(false);
    }
  }
  return (
    <>
      <IconButton
        icon={PictureInPicture2}
        label={t("Float this tab")}
        disabled={!ready}
        onClick={() => setConfirm(true)}
      />
      {confirm && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!opening) setConfirm(open);
          }}
          width="sm"
          title={t("Float this tab?")}
          actions={
            <>
              <Button disabled={opening} onClick={() => setConfirm(false)}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" busy={opening} disabled={!ready} onClick={start}>
                {t("Float tab")}
              </Button>
            </>
          }
        >
          <p>
            {t(
              "Watch this tab above other apps, including any pages it opens here. Some screen capture tools may still show it.",
            )}
          </p>
          <p className="mt-2 text-sm text-fg2">
            {t(
              "Unpin to use it as a separate window. Dock to take control beside your work. Closing the picture leaves the tab open.",
            )}
          </p>
        </Dialog>
      )}
    </>
  );
}

/** Remains mounted when the user moves from Browser to Chat. The same
 * connection must stay active for the entire session, even after rejoining. */
export function FloatingPicture() {
  const { view } = useStore(current);
  const owner = useLocalMacOwner();
  const ws = useWorkspace();
  const status = useStatus();
  const safe = owner && view?.status === status && ws.id === view.workspace && ws.state === "active";
  useLayoutEffect(() => {
    if (view && !safe) clear(view);
    return () => {
      if (view) clear(view);
    };
  }, [view, safe]);
  return safe && view ? <Session view={view} key={view.session} /> : null;
}

function Session({ view }: { view: View }) {
  const server = useCurrentServer().url;
  const engine = useEngine();
  const me = useOp("people.me", {}, { every: 3000, topics: ["devices"] });
  const tab = useOp(
    "browser.tab",
    { tab: view.tab },
    { every: 3000, topics: ["browser_tabs", "browser_profiles"] },
  );
  const valid =
    me.data?.role === "owner" &&
    !me.data.device_id &&
    !me.error &&
    !tab.error &&
    tab.data?.id === view.tab &&
    tab.data.profile_id === view.profile &&
    !!tab.data.live &&
    !privateEntry(tab.data) &&
    tab.data.state !== "closed";
  const [started, setStarted] = useState(false);
  const { session } = view;
  useLayoutEffect(() => {
    if (!valid) clear(view);
  }, [view, valid]);
  const onEnd = useEffectEvent((dock: boolean) => {
    if (current.get().view !== view) return;
    if (dock && valid && engine.getStatus() === view.status) {
      openPanel("browser-tab", view.tab);
    }
    clear(view);
  });
  useEffect(() => {
    const api = native();
    if (!api) {
      clear(view);
      return;
    }
    const target = api.webview.getCurrentWebview().label;
    let live = true;
    let off: (() => void) | undefined;
    const send = (change: Change) => api.core.invoke("browser_picture", { session, server, change });
    const close = () => {
      void send({ kind: "stop" }).catch(() => {});
    };
    const leave = () => {
      clear(view);
      close();
    };
    const active = () => live && current.get().view === view && engine.getStatus() === view.status;
    const open = async () => {
      const unsub = await api.event.listen(
        "picture-ended",
        ({ payload }) => {
          if (active() && payload?.session === session) onEnd(payload.dock === true);
        },
        { target },
      );
      if (!active()) return unsub();
      off = unsub;
      await send({ kind: "start", hindi: prefs.get().language === "hi" });
      if (!active()) return close();
      setStarted(true);
    };
    void open().catch((e: unknown) => {
      if (!active()) return;
      clear(view);
      toast(
        e === "busy" ? t("Close the other floating picture first.") : t("Couldn’t open a floating picture."),
      );
    });
    window.addEventListener("pagehide", leave);
    return () => {
      live = false;
      off?.();
      window.removeEventListener("pagehide", leave);
      close();
    };
  }, [session, server, engine, view]);
  return started && valid && tab.data ? <Stream tab={tab.data} view={view} server={server} /> : null;
}

function Stream({ tab, view, server }: { tab: Tab; view: View; server: string }) {
  const { frame, failed } = useLiveFrame(tab, false, true);
  const engine = useEngine();
  const latest = useEffectEvent(() => ({ frame, failed, state: tab.state }));
  useEffect(() => {
    let busy = false;
    let last = 0;
    let prior: typeof frame = null;
    const currentView = () => current.get().view === view && engine.getStatus() === view.status;
    // A still page sends one frame. Send a small heartbeat, never the same
    // image again. At most one command in flight. Skip superseded images.
    const send = async () => {
      if (busy || !currentView()) return;
      const { frame: next, failed, state } = latest();
      if (failed || state === "closed") throw Error();
      if (!next || (next === prior && Date.now() - last < 1800)) return;
      if (next.width > 1280 || next.height > 800 || next.data.length > 1024 * 1024) throw Error();
      busy = true;
      const api = native();
      if (!api) throw Error();
      await api.core.invoke("browser_picture", {
        session: view.session,
        server,
        change: {
          kind: "update",
          state,
          jpeg: next !== prior ? next.data : undefined,
        },
      });
      last = Date.now();
      prior = next;
      busy = false;
    };
    const timer = window.setInterval(
      () =>
        void send().catch(() => {
          if (!currentView()) return;
          clear(view);
          toast(t("The floating picture stopped. The tab was left open."));
        }),
      250,
    );
    return () => clearInterval(timer);
  }, [engine, view, server]);
  return null;
}
