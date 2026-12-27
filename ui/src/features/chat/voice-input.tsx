import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Segmented, store } from "@/kit";
import { Ear, micProblem, speechLanguage, type SpeechLanguage } from "./voice";
import { MicHelp } from "../settings/media-access";

export function microphoneError(err: unknown) {
  const why = micProblem(err);
  return why === "blocked"
    ? t("The microphone is not allowed. Allow it for Chausar in this computer's privacy settings.")
    : why === "none"
      ? t("No microphone was found.")
      : t("The microphone could not be started.");
}

export function quietInput(label?: string) {
  return label
    ? t("No microphone signal. Check mute on {name} or choose another input.", { name: label })
    : t("No microphone signal. Check mute or choose another input.");
}

export function inputError(err: unknown, deviceId: string) {
  return deviceId && micProblem(err) === "none"
    ? t("Selected microphone unavailable. Choose another input.")
    : microphoneError(err);
}

export function turnHint({
  checking,
  ready,
  allowed,
  hold,
  pressed,
  hasChat,
  speaking,
  off,
}: {
  checking: boolean;
  ready: boolean;
  allowed: boolean;
  hold: boolean;
  pressed: boolean;
  hasChat: boolean;
  speaking: boolean;
  off: boolean;
}) {
  if (checking) return t("Say a few words. Nothing is recorded or sent.");
  if (ready && !allowed) return t("The microphone is off.");
  if (hold) {
    if (pressed) return t("Release here to send. Slide away to cancel.");
    return hasChat
      ? t("Hold the button or focus it and hold Space. Release to send to this chat.")
      : t("Hold the button or focus it and hold Space. Release to start a chat.");
  }
  if (ready)
    return hasChat
      ? t("Complete sentences go to everyone in this chat.")
      : t("Your first complete sentence starts a new chat.");
  if (speaking) return off ? t("Microphone off") : t("Speak to interrupt.");
  return off ? t("Unmute to continue talking.") : t("Pause after a sentence to send it.");
}

type Input = { hold: boolean; deviceId: string; pause: number; speed: number };
export const talkKeys = ["V", "T", "K"] as const;
export type TalkKey = (typeof talkKeys)[number] | "";
const saved = store<Input>("chausar.voice.input", { hold: false, deviceId: "", pause: 900, speed: 1 });
export function selectedInput() {
  const id = saved.get().deviceId;
  return typeof id === "string" ? id : "";
}
const pauses = [600, 900, 1500, 2500, 4000];
export const speeds = [0.75, 1, 1.25, 1.5, 2];
export function readingSpeed() {
  const value = saved.get().speed;
  return speeds.includes(value) ? value : 1;
}

/** Per-device preferences. Never remember a service choice, authorization or
 * an open microphone. Changes in other windows only apply to the next call. */
export function useVoiceInput() {
  // A shortcut can start recording. Require a new choice in every call.
  const [talkKey, setKey] = useState<TalkKey>("");
  const [language, setLanguage] = useState<SpeechLanguage>(speechLanguage.get().value);
  const [settings, set] = useState<Input>(() => {
    const s = saved.get();
    return {
      hold: s.hold === true,
      deviceId: selectedInput(),
      pause: pauses.includes(s.pause) ? s.pause : 900,
      speed: speeds.includes(s.speed) ? s.speed : 1,
    };
  });
  return {
    settings,
    talkKey,
    setKey,
    language,
    setLanguage,
    change: (patch: Partial<Input>) => {
      set((current) => ({ ...current, ...patch }));
      saved.set((current) => ({ ...current, ...patch }));
    },
  };
}

const selectStyle = "min-w-0 max-w-full rounded-md border border-line bg-surface px-2 py-1 text-fg";

export function VoiceInput({
  talkKey,
  setKey,
  nameFirst,
  setNameFirst,
  canName,
  showDevices,
  settings,
  change,
  checking,
  setChecking,
}: Pick<ReturnType<typeof useVoiceInput>, "talkKey" | "setKey" | "settings" | "change"> & {
  nameFirst: boolean;
  setNameFirst: (value: boolean) => void;
  canName: boolean;
  showDevices: boolean;
  checking: boolean;
  setChecking: (value: boolean) => void;
}) {
  return (
    <div className="w-full max-w-md space-y-2 text-sm">
      <div className="flex flex-wrap items-center justify-center gap-2">
        <Segmented
          label={t("When to send")}
          value={settings.hold ? "hold" : nameFirst ? "named" : "open"}
          options={[
            { value: "open", label: t("Hands-free") },
            ...(canName ? [{ value: "named", label: t("Name first") }] : []),
            { value: "hold", label: t("Hold to talk") },
          ]}
          onChange={(v) => {
            setNameFirst(v === "named");
            if (v !== "named") change({ hold: v === "hold" });
          }}
        />
        {settings.hold && (
          <label className="flex items-center gap-1 text-fg2">
            {t("Talk key")}
            <select
              className={selectStyle}
              disabled={checking}
              value={talkKey}
              onChange={(e) => {
                const key = talkKeys.find((k) => k === e.target.value) ?? "";
                setKey(key);
                if (key)
                  e.target
                    .closest('[role="dialog"]')
                    ?.querySelector<HTMLButtonElement>("[data-voice-hold]")
                    ?.focus({ preventScroll: true });
              }}
            >
              <option value="">{t("Off")}</option>
              {talkKeys.map((key) => (
                <option key={key} value={key}>
                  {key}
                </option>
              ))}
            </select>
          </label>
        )}
        {!settings.hold && (
          <label className="flex flex-wrap items-center gap-1 text-fg2">
            {t("Send after silence")}
            <select
              className={selectStyle}
              value={settings.pause}
              onChange={(e) => change({ pause: Number(e.target.value) })}
            >
              {pauses.map((n) => (
                <option key={n} value={n}>
                  {t("{seconds} sec", { seconds: n / 1000 })}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {showDevices && (
        <div className="mt-4 space-y-3">
          <MicrophoneCheck
            settings={settings}
            change={change}
            checking={checking}
            setChecking={setChecking}
          />
        </div>
      )}
    </div>
  );
}
export function MicrophoneCheck({
  inSettings = false,
  settings,
  change,
  checking,
  setChecking,
}: Pick<ReturnType<typeof useVoiceInput>, "settings" | "change"> & {
  inSettings?: boolean;
  checking: boolean;
  setChecking: (value: boolean) => void;
}) {
  const [blocked, block] = useState(false);
  const [actual, label] = useState("");
  const [devices, list] = useState<MediaDeviceInfo[]>([]);
  const [level, setLevel] = useState(0);
  const [message, notify] = useState("");
  const test = useRef<Ear | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const refresh = useCallback(() => {
    // Some browser views expose only the default input.
    void navigator.mediaDevices
      .enumerateDevices?.()
      .then((items) => {
        list(items.filter((i) => i.kind === "audioinput" && !!i.deviceId && i.deviceId !== "default"));
      })
      .catch(() => list([]));
  }, []);
  const stop = useCallback(() => {
    if (!test.current) return;
    test.current.stop();
    test.current = null;
    clearTimeout(timer.current);
    setChecking(false);
    setLevel(0);
  }, [setChecking]);
  useEffect(() => {
    refresh();
    const media = navigator.mediaDevices;
    media.addEventListener?.("devicechange", refresh);
    return () => media.removeEventListener?.("devicechange", refresh);
  }, [refresh]);
  useLayoutEffect(() => {
    const cancel = () => {
      if (test.current) {
        stop();
        notify(t("Microphone test stopped."));
      }
    };
    const hide = () => {
      if (document.hidden) cancel();
    };
    window.addEventListener("pagehide", cancel);
    window.addEventListener("blur", cancel);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("pagehide", cancel);
      window.removeEventListener("blur", cancel);
      document.removeEventListener("visibilitychange", hide);
      stop();
    };
  }, [stop]);
  const check = async () => {
    if (test.current) {
      stop();
      notify(t("Microphone test stopped."));
      return;
    }
    block(false);
    label("");
    const mic = new Ear();
    mic.meterOnly = true;
    test.current = mic;
    let heard = false;
    setChecking(true);
    notify(t("Starting microphone"));
    mic.onLevel = (value) => {
      if (test.current !== mic) return;
      setLevel(value);
      if (!heard && value > 0.12) {
        heard = true;
        notify(t("Sound detected."));
      }
    };
    mic.onEnded = () => {
      if (test.current !== mic) return;
      stop();
      notify(t("Microphone disconnected. Choose another input and try again."));
    };
    try {
      await mic.start(settings.deviceId);
      if (test.current !== mic) return mic.stop();
      refresh();
      label(mic.inputLabel ?? "");
      notify(t("Checking the microphone for 8 seconds."));
      timer.current = setTimeout(() => {
        if (test.current !== mic) return;
        const result = heard ? t("Sound detected. Microphone off.") : quietInput(mic.inputLabel);
        stop();
        notify(result);
      }, 8000);
    } catch (err) {
      if (test.current !== mic) return;
      stop();
      block(micProblem(err) === "blocked");
      notify(inputError(err, settings.deviceId));
      refresh();
    }
  };
  const stale = settings.deviceId && !devices.some((d) => d.deviceId === settings.deviceId);
  return (
    <div className="w-full max-w-md space-y-2 text-sm">
      <div className="flex items-center gap-2">
        <select
          className={selectStyle + " flex-1"}
          aria-label={t("Microphone")}
          disabled={checking}
          value={settings.deviceId}
          onChange={(e) => {
            block(false);
            label("");
            notify("");
            change({ deviceId: e.target.value });
          }}
        >
          <option value="">{t("Default microphone")}</option>
          {stale && <option value={settings.deviceId}>{t("Previously selected microphone")}</option>}
          {devices.map((d, i) => (
            <option key={d.deviceId} value={d.deviceId}>
              {d.label || t("Microphone {n}", { n: i + 1 })}
            </option>
          ))}
        </select>
        <Button size="sm" onClick={() => void check()}>
          {checking ? t("Stop test") : t("Test mic")}
        </Button>
      </div>
      {actual && checking && (
        <p className="text-xs break-words text-fg2">{t("Testing {name}", { name: actual })}</p>
      )}
      {checking && (
        <meter min={0} max={1} value={level} aria-label={t("Microphone level")} className="block w-full" />
      )}
      <p className="text-xs text-fg2" aria-live="polite">
        {message || t("Test sound levels here. No recording, upload or charge.")}
      </p>
      {blocked && <MicHelp inlineButton={!inSettings} />}
    </div>
  );
}
