import { useCallback, useEffect, useRef, useState } from "react";
import { language, locale, t } from "@/i18n";
import { Button, Segmented, Switch, prefs, useStore } from "@/kit";
import { browserNotice, useMuted } from "@/features/home/notice-delivery";
import { NoticeExample } from "./notice-example";

type Config = {
  enabled: boolean;
  previews: boolean;
  muted_until: number;
  sound?: boolean;
  finished_sound?: boolean;
  permission?: "ask" | "blocked" | "allowed" | "silent" | "unavailable";
};
type Change =
  | { kind: "enabled" | "previews" | "sound" | "finished_sound"; on: boolean }
  | { kind: "mute"; minutes: number };
type Command = { change?: Change; test?: boolean; finished?: boolean; hindi?: boolean; authorize?: boolean };
type Shell = { core?: { invoke: (name: string, input?: Command) => Promise<Config> } };
type Feedback = "requested" | "shown" | "failed" | "blocked" | "unknown";

export function Notices() {
  return window.__TAURI__ ? <SystemNotices /> : <BrowserNotices />;
}

function TestFeedback({ result }: { result?: Feedback }) {
  if (!result) return null;
  const error = result === "failed" || result === "blocked";
  return (
    <p role={error ? "alert" : "status"} className={error ? "text-sm text-fail" : "text-sm text-fg2"}>
      {result === "blocked"
        ? t("Allow notifications on this device and try again.")
        : result === "failed"
          ? t("The test failed. Check this device’s notification settings and try again.")
          : result === "shown"
            ? t("The browser reports that it showed the test notice.")
            : result === "unknown"
              ? t("Chausar could not confirm the test. Check this device’s notifications.")
              : t(
                  "Test requested on this device. If no test appears, allow Chausar notifications in system settings.",
                )}
    </p>
  );
}

function SystemNotices() {
  const invoke = (window.__TAURI__ as Shell).core?.invoke;
  const [config, set] = useState<Config>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [feedback, report] = useState<Feedback>();
  const serial = useRef(0);
  const run = useCallback(
    async (input: Command = {}) => {
      const version = ++serial.current;
      if (input.change || input.test || input.authorize) setBusy(true);
      report(undefined);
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
        if (input.test) report("requested");
      } catch (error) {
        if (serial.current !== version) return;
        if (input.test && error !== "muted" && error !== "local" && error !== "settings") {
          report(error === "blocked" ? "blocked" : error === "delivery" ? "failed" : "unknown");
        } else setFailed(true);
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
          hint={t("Applies to notices on this computer.")}
          change={(change) => void run({ change })}
          authorize={() => void run({ authorize: true })}
          test={(finished) => void run({ test: true, finished, hindi: language() === "hi" })}
          clear={() => report(undefined)}
        />
      )}
      <TestFeedback result={feedback} />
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
  const can = typeof window.Notification === "function";
  const [permission, refresh] = useState(() => (can ? Notification.permission : "denied"));
  const [busy, setBusy] = useState(false);
  const [feedback, report] = useState<Feedback>();
  const last = useRef<Notification | undefined>(undefined);
  const clear = useCallback(() => {
    const old = last.current;
    last.current = undefined;
    old?.close();
    report(undefined);
  }, []);
  useEffect(() => {
    if (!can) return;
    const update = () => refresh(Notification.permission);
    window.addEventListener("focus", update);
    return () => window.removeEventListener("focus", update);
  }, [can]);
  useEffect(
    () => clear,
    [
      clear,
      permission,
      p.desktopNotices,
      p.noticePreviews,
      p.noticesMutedUntil,
      p.noticeSound,
      p.finishedSound,
    ],
  );
  const change = async (input: Change) => {
    clear();
    if (input.kind === "enabled") {
      if (input.on && Notification.permission !== "granted") {
        setBusy(true);
        try {
          const answer = await Notification.requestPermission();
          refresh(answer);
          if (answer !== "granted") {
            if (answer === "default") report("blocked");
            return;
          }
        } catch {
          report("blocked");
          return;
        } finally {
          setBusy(false);
        }
      }
      prefs.set((v) => ({ ...v, desktopNotices: input.on, noticePreviews: false, noticesMutedUntil: 0 }));
    } else if (input.kind === "previews") prefs.set((v) => ({ ...v, noticePreviews: input.on }));
    else if (input.kind === "sound") prefs.set((v) => ({ ...v, noticeSound: input.on }));
    else if (input.kind === "finished_sound") prefs.set((v) => ({ ...v, finishedSound: input.on }));
    else if (input.kind === "mute")
      prefs.set((v) => ({ ...v, noticesMutedUntil: input.minutes ? Date.now() + 60000 * input.minutes : 0 }));
  };
  const test = (finished: boolean) => {
    clear();
    refresh(Notification.permission);
    const note = browserNotice(
      t("This is a test"),
      t("A notice from Chausar looks like this."),
      "test",
      finished ? "agent_done" : "test",
    );
    if (!note) return report(Notification.permission === "granted" ? "failed" : "blocked");
    last.current = note;
    report("requested");
    note.onshow = () => {
      if (last.current === note) report("shown");
    };
    note.onerror = () => {
      if (last.current === note) report("failed");
    };
  };
  return (
    <div className="space-y-3">
      <Controls
        config={{
          enabled: p.desktopNotices && permission === "granted",
          previews: p.noticePreviews,
          muted_until: p.noticesMutedUntil,
          sound: p.noticeSound === true,
          finished_sound: p.finishedSound === true,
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
        test={test}
        clear={clear}
      />
      <TestFeedback result={feedback} />
    </div>
  );
}

function Controls({
  config,
  busy,
  hint,
  change,
  test,
  clear,
  authorize,
}: {
  config: Config;
  busy: boolean;
  hint: string;
  change: (value: Change) => void;
  test: (finished: boolean) => void;
  clear: () => void;
  authorize?: () => void;
}) {
  const muted = useMuted(config.muted_until);
  const [sample, choose] = useState<"finished" | "other">("finished");
  const soundControls = typeof config.sound === "boolean" && typeof config.finished_sound === "boolean";
  const blocked = config.permission === "blocked" || config.permission === "unavailable";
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
          {blocked && (
            <p role="status" className="text-sm text-fg2">
              {config.permission === "blocked"
                ? t("Notices are blocked. Allow Chausar notifications in system settings.")
                : t("System notification permission is unavailable. Reopen the installed app and try again.")}
            </p>
          )}
          {config.permission === "ask" && (
            <Button
              size="sm"
              className="max-w-full !h-auto min-h-8 !whitespace-normal"
              disabled={busy}
              onClick={authorize}
            >
              {t("Allow notices on this computer")}
            </Button>
          )}
          <Switch
            label={t("Show notice previews")}
            hint={t("Previews may reveal workspace names, requests and messages on your lock screen.")}
            disabled={busy}
            checked={config.previews}
            onChange={(on) => change({ kind: "previews", on })}
          />
          <NoticeExample previews={config.previews} />
          {soundControls && (
            <>
              <Switch
                label={t("Sound when work finishes")}
                hint={t("Only for finished work your agent and chat settings allow.")}
                disabled={busy}
                checked={config.finished_sound === true}
                onChange={(on) => change({ kind: "finished_sound", on })}
              />
              <Switch
                label={t("Sound for other notices")}
                hint={t("Includes questions, approvals and reminders.")}
                disabled={busy}
                checked={config.sound === true}
                onChange={(on) => change({ kind: "sound", on })}
              />
              <p className="text-sm text-mute">
                {config.permission === "silent" && (config.sound || config.finished_sound)
                  ? t("System sounds are off for Chausar. Allow sounds in notification settings.")
                  : t("Quiet hours apply to workspace notices. Your device controls the sound and volume.")}
              </p>
            </>
          )}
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
              {!blocked && config.permission !== "ask" && (
                <div className="space-y-2 border-t border-line pt-4">
                  <p className="text-sm font-medium">{t("Test on this device only")}</p>
                  <div className="flex flex-wrap items-center gap-2">
                    {soundControls && (
                      <Segmented
                        value={sample}
                        onChange={(value) => {
                          clear();
                          choose(value);
                        }}
                        label={t("Notice to test")}
                        options={[
                          { value: "finished", label: t("Work finished"), disabled: busy },
                          { value: "other", label: t("Other notices"), disabled: busy },
                        ]}
                      />
                    )}
                    <Button size="sm" disabled={busy} onClick={() => test(sample === "finished")}>
                      {t("Send a test notice")}
                    </Button>
                  </div>
                  {soundControls && (
                    <p className="text-sm text-mute">
                      {(sample === "finished" ? config.finished_sound : config.sound)
                        ? t("This test asks your device to play a sound.")
                        : t("This test requests a silent notice.")}
                    </p>
                  )}
                </div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}
