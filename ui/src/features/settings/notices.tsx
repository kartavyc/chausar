import { useCallback, useEffect, useRef, useState } from "react";
import { language, locale, t } from "@/i18n";
import { Button, Switch, prefs, useStore } from "@/kit";
import { browserNotice, useMuted } from "@/features/home/notice-delivery";

type Config = { enabled: boolean; previews: boolean; muted_until: number };
type Change =
  { kind: "enabled"; on: boolean } | { kind: "previews"; on: boolean } | { kind: "mute"; minutes: number };
type Command = { change?: Change; test?: boolean; hindi?: boolean };
type Shell = { core?: { invoke: (name: string, input?: Command) => Promise<Config> } };

export function Notices() {
  return window.__TAURI__ ? <SystemNotices /> : <BrowserNotices />;
}

function SystemNotices() {
  const invoke = (window.__TAURI__ as Shell).core?.invoke;
  const [config, set] = useState<Config>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [tested, setTested] = useState(false);
  const serial = useRef(0);
  const run = useCallback(
    async (input: Command = {}) => {
      const version = ++serial.current;
      if (input.change || input.test) setBusy(true);
      setTested(false);
      try {
        const next = await invoke?.("notice_preferences", input);
        if (
          !next ||
          typeof next.enabled !== "boolean" ||
          typeof next.previews !== "boolean" ||
          !Number.isSafeInteger(next.muted_until)
        )
          throw Error();
        if (serial.current !== version) return;
        set(next);
        setFailed(false);
        setTested(!!input.test);
      } catch {
        if (serial.current === version) setFailed(true);
      } finally {
        if (serial.current === version) setBusy(false);
      }
    },
    [invoke],
  );
  useEffect(() => {
    let closed = false;
    let off: (() => void) | undefined;
    const refresh = () => {
      if (!closed) void run();
    };
    refresh();
    window.addEventListener("focus", refresh);
    window.__TAURI__?.event
      ?.listen?.("notice-preferences-changed", refresh)
      .then((cancel) => {
        if (closed) cancel();
        else off = cancel;
      })
      .catch(() => {
        /* A focus refresh also catches changes in another window. */
      });
    return () => {
      closed = true;
      off?.();
      window.removeEventListener("focus", refresh);
    };
  }, [run]);
  return (
    <div className="space-y-3">
      {config && (
        <Controls
          config={config}
          busy={busy || failed}
          hint={t("For workspaces on this computer. Your system settings also control which notices appear.")}
          change={(change) => void run({ change })}
          test={() => void run({ test: true, hindi: language() === "hi" })}
        />
      )}
      {tested && (
        <p role="status" className="text-sm text-fg2">
          {t("If no test appears, allow Chausar notifications in system settings.")}
        </p>
      )}
      {failed && (
        <div className="space-y-2">
          <p role="alert" className="text-fail">
            {t("Chausar could not confirm your notice settings. Focus this window and try again.")}
          </p>
          <Button size="sm" onClick={() => void run()}>
            {t("Try again")}
          </Button>
        </div>
      )}
      {!config && !failed && (
        <p role="status" className="text-fg2">
          {t("Checking this device…")}
        </p>
      )}
    </div>
  );
}

function BrowserNotices() {
  const p = useStore(prefs);
  const can = "Notification" in window;
  const [permission, refresh] = useState(() => (can ? Notification.permission : "denied"));
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!can) return;
    const update = () => refresh(Notification.permission);
    window.addEventListener("focus", update);
    return () => window.removeEventListener("focus", update);
  }, [can]);
  const change = async (input: Change) => {
    setFailed(false);
    if (input.kind === "enabled") {
      if (input.on && Notification.permission !== "granted") {
        setBusy(true);
        try {
          const answer = await Notification.requestPermission();
          refresh(answer);
          if (answer !== "granted") return;
        } catch {
          setFailed(true);
          return;
        } finally {
          setBusy(false);
        }
      }
      prefs.set((v) => ({ ...v, desktopNotices: input.on, noticePreviews: false, noticesMutedUntil: 0 }));
    } else if (input.kind === "previews") prefs.set((v) => ({ ...v, noticePreviews: input.on }));
    else
      prefs.set((v) => ({ ...v, noticesMutedUntil: input.minutes ? Date.now() + 60000 * input.minutes : 0 }));
  };
  return (
    <div className="space-y-3">
      <Controls
        config={{
          enabled: p.desktopNotices && permission === "granted",
          previews: p.noticePreviews,
          muted_until: p.noticesMutedUntil,
        }}
        busy={busy || permission === "denied"}
        hint={
          !can
            ? t("This browser cannot show notices.")
            : permission === "denied"
              ? t("Notices are blocked for this site. Allow them in the browser’s settings first.")
              : t("Only while Chausar is open in the background.")
        }
        change={(input) => void change(input)}
        test={() =>
          setFailed(!browserNotice(t("This is a test"), t("A notice from Chausar looks like this."), "test"))
        }
      />
      {failed && (
        <p role="alert" className="text-fail">
          {t("This browser cannot show notices.")}
        </p>
      )}
    </div>
  );
}

function Controls({
  config,
  busy,
  hint,
  change,
  test,
}: {
  config: Config;
  busy: boolean;
  hint: string;
  change: (value: Change) => void;
  test: () => void;
}) {
  const muted = useMuted(config.muted_until);
  return (
    <div className="space-y-4">
      <Switch
        label={t("Tell me when something needs me")}
        hint={hint}
        disabled={busy}
        checked={config.enabled}
        onChange={(on) => change({ kind: "enabled", on })}
      />
      {config.enabled && (
        <>
          <Switch
            label={t("Show notice previews")}
            hint={t("Previews may reveal workspace names, requests and messages on your lock screen.")}
            disabled={busy}
            checked={config.previews}
            onChange={(on) => change({ kind: "previews", on })}
          />
          {muted ? (
            <div className="flex flex-wrap items-center gap-3">
              <p role="status">
                {t("Paused until {time}", {
                  time: new Date(config.muted_until).toLocaleTimeString(locale(), {
                    hour: "numeric",
                    minute: "2-digit",
                  }),
                })}
              </p>
              <Button disabled={busy} size="sm" onClick={() => change({ kind: "mute", minutes: 0 })}>
                {t("Resume notices")}
              </Button>
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-2">
                <span className="mr-1 text-fg2">{t("Pause notices")}</span>
                {[15, 60, 480].map((minutes) => (
                  <Button
                    key={minutes}
                    size="sm"
                    disabled={busy}
                    onClick={() => change({ kind: "mute", minutes })}
                  >
                    {minutes === 15 ? t("15 minutes") : minutes === 60 ? t("1 hour") : t("8 hours")}
                  </Button>
                ))}
              </div>
              <Button size="sm" disabled={busy} onClick={test}>
                {t("Send a test notice")}
              </Button>
            </>
          )}
        </>
      )}
    </div>
  );
}
