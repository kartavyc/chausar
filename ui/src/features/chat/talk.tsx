/** Dictation only writes to the draft. Voice mode is an explicit separate action. */
import { Mic, Square as StopIcon } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { asError, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Popover, Spinner, toastError, useStore } from "@/kit";
import { selectedInput, inputError, MicrophoneCheck, useVoiceInput } from "./voice-input";
import { goToSetting } from "../settings/target";
import { VoiceSetup } from "./voice-setup";
import { Ear, base64, canRecord, canHear, listenIn, speechLanguage, timings } from "./voice";

export function useVoice({ draftKey, add }: { draftKey: string; add: (text: string) => void }) {
  const preference = useStore(speechLanguage).value;
  const status = useOp("voice.status", {});
  const call = useCall();
  const [recording, setRecording] = useState<string | null>(null);
  const [stage, setStage] = useState<"listening" | "hearing">("listening");
  const [level, setLevel] = useState(0);
  const [problem, setProblem] = useState<string | null>(null);
  const [inflight, setInflight] = useState(0);
  const ear = useRef<Ear | null>(null);
  const sequence = useRef(Promise.resolve());
  const mode = recording === draftKey ? "dictate" : null;
  const end = () => {
    ear.current?.cut();
    ear.current?.stop();
    ear.current = null;
    setRecording(null);
    setLevel(0);
  };
  useLayoutEffect(
    () => () => {
      ear.current?.stop();
      ear.current = null;
    },
    [draftKey],
  );

  const begin = async () => {
    const consent = status.data;
    if (!consent || ear.current) return;
    const language = listenIn(preference);
    setProblem(null);
    const e = new Ear();
    ear.current = e;
    setRecording(draftKey);
    setStage("listening");
    e.pause = 1500;
    e.onLevel = setLevel;
    e.onStart = () => setStage("hearing");
    e.onEnded = () => {
      if (ear.current === e) end();
    };
    e.onUtterance = (blob, endedAt) => {
      setStage("listening");
      setInflight((n) => n + 1);
      // Keep the original draft and consent, even when a slow transcription finishes later.
      sequence.current = sequence.current
        .then(async () => {
          const result = await call("voice.hear", {
            audio: await base64(blob),
            language,
            expected_listen: consent.listen,
            expected_keep: consent.keep,
          });
          timings.heard.push(Math.round(performance.now() - endedAt));
          if (result.text.trim()) add(result.text.trim());
        })
        .catch((e) => {
          toastError(asError(e));
        })
        .finally(() => setInflight((n) => n - 1));
    };
    const device = selectedInput();
    try {
      await e.start(device);
      if (ear.current !== e) e.stop();
    } catch (error) {
      if (ear.current !== e) return;
      end();
      setProblem(inputError(error, device));
    }
  };
  return {
    status,
    preference,
    mode,
    stage: inflight ? "writing" : mode ? stage : "off",
    level,
    problem,
    end,
    dictate: () => (mode ? end() : void begin()),
  } as const;
}

export function VoiceButtons({ v }: { v: ReturnType<typeof useVoice> }) {
  const [open, setOpen] = useState(false);
  if (!canRecord) return null;
  const checking = v.status.isPending;
  const ready = !!v.mode || canHear(v.status.data, v.preference);
  return (
    <Popover
      open={open && !ready && !checking}
      onOpenChange={(o) => setOpen(o && !ready && !checking)}
      trigger={
        <Button
          kind={v.mode ? "primary" : "ghost"}
          size="sm"
          icon={v.mode ? StopIcon : Mic}
          aria-label={v.mode ? t("Stop listening") : t("Dictate")}
          title={v.mode ? t("Stop listening") : t("Speak instead of typing")}
          disabled={checking && !ready}
          aria-pressed={!!v.mode}
          className="px-2 transition-none @min-[29rem]/controls:ml-1"
          onClick={ready ? v.dictate : undefined}
        >
          <span className="hidden @min-[29rem]/controls:inline">
            {v.mode ? t("Stop listening") : t("Dictate")}
          </span>
        </Button>
      }
      side="top"
      label={t("Speaking to Chausar")}
    >
      <VoiceSetup />
    </Popover>
  );
}

/** The dock must stay compact. Opening a full settings route here would replace it. */
function DockInput() {
  const [open, setOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const { settings, change } = useVoiceInput();
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Check microphone")}
      </Button>
      {open && (
        <Dialog open onOpenChange={setOpen} title={t("Check microphone")}>
          <MicrophoneCheck
            settings={settings}
            change={change}
            checking={checking}
            setChecking={setChecking}
          />
        </Dialog>
      )}
    </>
  );
}

export function VoiceLine({ v }: { v: ReturnType<typeof useVoice> }) {
  if (v.problem)
    return (
      <div className="flex flex-wrap items-center gap-2 px-3.5 pt-2 text-sm">
        <p role="alert" className="text-fail">
          {v.problem}
        </p>
        {new URLSearchParams(location.search).get("compact") === "1" ? (
          <DockInput />
        ) : (
          <Button size="sm" onClick={() => goToSetting("media-access")}>
            {t("Check microphone")}
          </Button>
        )}
      </div>
    );
  if (v.stage === "off") return null;
  return (
    <div className="flex items-center gap-2.5 px-3.5 pt-2 text-sm text-fg2">
      <span aria-hidden className="flex h-3 w-8 items-center gap-0.5">
        {[0.15, 0.35, 0.6, 0.35, 0.15].map((w, i) => (
          <span
            key={i}
            className="w-1 rounded-full bg-fg2"
            style={{ height: Math.max(3, Math.min(12, 3 + v.level * 40 * w)) }}
          />
        ))}
      </span>
      <span role="status" className="min-w-0 flex-1">
        {v.stage === "writing" ? (
          <>
            <Spinner size={12} className="mr-1.5 inline" />
            {t("Writing it down")}
          </>
        ) : v.stage === "hearing" ? (
          t("Hearing you")
        ) : (
          t("Listening")
        )}
      </span>
      {v.mode && (
        <Button size="sm" kind="ghost" onClick={v.end} className="touch:h-9">
          <StopIcon size={10} fill="currentColor" aria-hidden /> {t("Stop")}
        </Button>
      )}
    </div>
  );
}
