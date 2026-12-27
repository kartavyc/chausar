import { AudioLines, Mic, MicOff, PhoneOff, ShieldCheck, Square, Volume2, VolumeX, X } from "lucide-react";
import { Dialog as D } from "radix-ui";
import { useLayoutEffect, useState } from "react";
import { useOwner } from "@/shell/role";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { VoiceSample, VoiceWork, TypedTurn } from "./voice-controls";
import { Transcript, Signal } from "./voice-transcript";
import { Audience } from "./audience";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, IconButton, Spinner } from "@/kit";
import { go } from "@/shell/router";
import { stopMessagePlayback, canHear, canRecord, useVoices, useLatest, canSpeak } from "./voice";
import { useVoiceCall, type VoiceTarget } from "./voice-call";
import { MicHelp } from "../settings/media-access";
import { VoiceSetup } from "./voice-setup";
import { HoldToTalk } from "./voice-hold";
import { VoiceInput, speeds, turnHint } from "./voice-input";
import { VoiceChoices } from "./voice-choices";
import { openPanel } from "@/shell/panel";

export function VoiceMode({
  disabled,
  onVisible,
  ...target
}: VoiceTarget & { disabled: boolean; onVisible?: (value: boolean) => void }) {
  const [open, change] = useState(false);
  const setOpen = (value: boolean) => {
    if (value) stopMessagePlayback();
    change(value);
    onVisible?.(value);
  };
  const ws = useWorkspace();
  const server = useCurrentServer();
  return (
    <D.Root open={open} onOpenChange={setOpen}>
      <D.Trigger asChild>
        <Button
          size="sm"
          disabled={disabled}
          icon={AudioLines}
          aria-label={t("Voice mode")}
          title={t("Voice mode")}
          className="rounded-full border-transparent bg-accent-soft text-accent-text @max-[24rem]/controls:px-2!"
        >
          <span className="hidden @min-[24rem]/controls:inline">{t("Voice mode")}</span>
        </Button>
      </D.Trigger>
      {open && (
        <D.Portal>
          <D.Overlay className="anim-fade fixed inset-0 z-40 bg-scrim" />
          <D.Content
            aria-describedby={undefined}
            className="fixed left-1/2 top-1/2 z-40 flex h-[min(44rem,calc(100dvh-3rem))] w-[min(44rem,calc(100vw-2rem))] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-line bg-surface text-fg shadow-lift outline-none narrow:h-dvh narrow:w-full narrow:rounded-none"
          >
            <Studio key={server.id + ":" + ws.id} target={target} close={() => setOpen(false)} />
          </D.Content>
        </D.Portal>
      )}
    </D.Root>
  );
}

function Studio({ target: current, close }: { target: VoiceTarget; close: () => void }) {
  // Changing the Home default in another window is for the next call.
  // Keep this call's header, typed drafts and audio bound to the same person.
  const [start] = useState(current);
  const target = start.home ? start : current;
  const [live, setLive] = useState(false);
  const v = useVoiceCall(target, live);
  const [checking, setChecking] = useState(false);
  const { hold } = v.settings;
  const pressed = v.capture === "starting" || v.capture === "listening" || v.capture === "hearing";
  useVoices();
  const hasVoice = canSpeak && speechSynthesis.getVoices().some((v) => v.localService);
  const ws = useWorkspace();
  const server = useCurrentServer();
  const host = new URL(server.url).hostname;
  const local =
    (server.url === window.__CHAUSAR__?.url || server.url === window.location.origin) &&
    /^(localhost|127\.0\.0\.1|\[::1\])$/.test(host);
  const onDevice = useOp("voice.local_status", {});
  const normal = useOp("voice.status", {});
  const owner = useOwner();
  useLayoutEffect(() => {
    if (start.home && !owner) close();
  }, [start, owner, close]);
  const options = useOp("voice.live_status", {}, { enabled: owner === true, topics: ["connections"] });
  const [useSettings, chooseSettings] = useState(false);
  const [consented, lock] = useState<{ personal: boolean; settings: NonNullable<typeof normal.data> }>();
  // Changing the language must not silently move transcription to a paid service.
  const personal = consented?.personal ?? (!useSettings && !!onDevice.data?.ready);
  const consent = consented?.settings ?? (personal ? onDevice.data : normal.data);
  const typing = v.capture === "typing";
  const ready = v.capture === "ready";
  const keyboard = () => {
    if (checking || v.writing) return;
    lock(undefined);
    setLive(false);
    v.keyboard();
  };
  const off = v.capture === "muted";
  const denied = (live || consent?.listen === "openai") && !owner;
  const available = live ? options.data?.connected : canHear(consent, v.language);
  const allowed =
    !onDevice.isPending && !normal.isPending && !!consent && canRecord && available && v.online && !denied;
  const begin = () => {
    if (!typing && consent && allowed && !checking) {
      lock({ settings: consent, personal });
      void v.begin(consent, personal);
    }
  };
  const end = () => {
    v.stop();
    close();
  };
  const resetAudio = () => {
    v.reset();
    lock(undefined);
    setLive(false);
    chooseSettings(false);
  };
  const controls = useLatest({ ready, typing, hold, off, begin, mute: v.mute, interrupt: v.interrupt });
  useLayoutEffect(() => {
    const key = (e: KeyboardEvent) => {
      const c = controls.current;
      if (
        c.ready ||
        e.repeat ||
        e.defaultPrevented ||
        e.isComposing ||
        e.key === "Dead" ||
        e.key === "Process" ||
        !e.altKey ||
        e.metaKey ||
        e.ctrlKey ||
        e.shiftKey
      )
        return;
      if (e.code === "KeyM" && !c.hold && !c.typing) (c.off ? c.begin : c.mute)();
      else if (e.code === "KeyI") c.interrupt();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [controls]);
  const agents = target.recipients.map((a) => agentName(a)).join(", ");
  const note = !local ? t("Audio goes to {host} for transcription.", { host }) : "";
  const privacy = live
    ? t("Live audio via OpenAI. Speech and replies leave this device. Charges apply.")
    : consent?.listen === "openai"
      ? t("OpenAI transcribes your voice. Charges apply.")
      : local
        ? t("Transcribed on this device.")
        : "";
  const problem = v.error || (!typing && (onDevice.error?.message || (!personal && normal.error?.message)));
  return (
    <>
      <header className="flex items-center gap-3 px-6 py-4 narrow:px-4">
        <AudioLines className="shrink-0 text-accent-text" aria-hidden size={22} />
        <div className="min-w-0 flex-1">
          <D.Title className="font-semibold">{t("Voice mode")}</D.Title>
          <p className="truncate text-xs text-fg2">{[ws.name, agents].filter(Boolean).join(" · ")}</p>
        </div>
        {v.room && !ready && (
          <Button
            kind="ghost"
            size="sm"
            onClick={() => {
              end();
              if (!target.conversationId) go("/chat/" + v.room);
            }}
          >
            {t("Open chat")}
          </Button>
        )}
        <D.Close asChild>
          <IconButton icon={X} label={t("Close")} plainTip />
        </D.Close>
      </header>
      <div className="flex min-h-0 flex-1 flex-col overflow-auto px-6 narrow:px-4">
        {(ready || typing || off) && (
          <div className="mb-2 flex min-w-0 justify-center">
            <Audience />
          </div>
        )}
        <div className="flex flex-col items-center justify-center rounded-xl bg-gradient-to-b from-surface to-accent-soft px-4 pb-4 text-center">
          {typing && !v.speaking ? (
            <MicOff size={19} aria-hidden className="my-2 text-accent-text" />
          ) : ready ? (
            <div className="mt-2 mb-2 grid size-12 place-items-center rounded-full bg-accent-soft text-accent-text">
              <AudioLines size={26} strokeWidth={1.5} aria-hidden />
            </div>
          ) : v.speaking && v.sentence ? (
            <p className="my-4 line-clamp-3 max-w-md text-lg font-medium text-accent-text">
              {v.sentence.say}
            </p>
          ) : (
            <Signal levels={v.levels} />
          )}
          <h2 role="status" className="text-2xl font-semibold tracking-tight">
            {checking
              ? t("Testing microphone")
              : ready && !allowed
                ? onDevice.isPending || normal.isPending
                  ? t("Loading")
                  : t("Set up voice mode")
                : typing && !hasVoice
                  ? t("Keyboard mode")
                  : v.state}
          </h2>
          <p className="mt-2 max-w-sm text-sm text-fg2">
            {typing
              ? hasVoice
                ? t("Microphone off. Only device voices can read replies.")
                : t("Microphone off. No device voice is available. Read replies below.")
              : turnHint({
                  checking,
                  ready,
                  allowed: !!allowed,
                  hold,
                  pressed,
                  hasChat: !!v.room,
                  speaking: !!v.speaking,
                  off,
                })}
          </p>
        </div>
        {problem && (
          <p role="alert" className="pt-3 text-center text-sm text-fail">
            {problem}
          </p>
        )}
        {v.blocked && (
          <div className="mx-auto max-w-md px-3 py-2 text-center">
            <MicHelp />
          </div>
        )}
        {v.unspoken && <p className="pt-3 text-center text-sm text-fg2">{v.unspoken}</p>}
        {ready ? (
          <div className="mx-auto flex w-full flex-1 flex-col items-center gap-2 py-3">
            {canRecord && (
              <VoiceInput
                language={v.language}
                setLanguage={v.setLanguage}
                talkKey={v.talkKey}
                setKey={v.setKey}
                live={live}
                settings={v.settings}
                change={v.change}
                checking={checking}
                setChecking={setChecking}
              />
            )}
            {canRecord && (
              <VoiceChoices
                agents={target.recipients}
                live={live}
                options={owner ? options.data : undefined}
                choose={setLive}
                connect={() => {
                  end();
                  openPanel("connector", "openai");
                }}
              />
            )}
            {!canRecord ? (
              <p>{t("This browser cannot use a microphone.")}</p>
            ) : onDevice.isPending || normal.isPending ? (
              <Spinner label={t("Loading")} />
            ) : denied ? (
              <p>{t("Only the owner can send voice to OpenAI.")}</p>
            ) : !available && !live ? (
              consent?.ready && !consent.hindi ? (
                <p role="status" className="text-sm text-fg2">
                  {t("This speech model supports English only. Choose English or a multilingual model.")}
                </p>
              ) : (
                <VoiceSetup inCall />
              )
            ) : (
              <>
                <p className="max-w-md text-center text-sm text-fg2">
                  {t(
                    "Your typed draft and attachments stay in the composer. Only the transcript is sent to the chat.",
                  )}
                </p>
                <p className="max-w-sm text-center text-xs text-fg2">
                  {hold
                    ? t("Alt + I to interrupt. Esc to end.")
                    : t("Alt + M to mute or unmute. Alt + I to interrupt. Esc to end.")}
                </p>
              </>
            )}
            {!live &&
              owner &&
              onDevice.data?.ready &&
              normal.data &&
              (normal.data.keep || normal.data.listen === "openai") && (
                <label className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={useSettings}
                    onChange={(e) => chooseSettings(e.target.checked)}
                  />
                  {normal.data.listen === "openai"
                    ? normal.data.keep
                      ? t("Use OpenAI and keep recordings for this call")
                      : t("Use OpenAI for this call")
                    : t("Keep recordings for this call")}
                </label>
              )}
          </div>
        ) : (
          <>
            <div className="flex items-center gap-3 px-6 py-4 text-sm font-semibold narrow:px-3">
              {t("Transcript")}
              <span className="h-px flex-1 bg-line" />
            </div>
            <Transcript voice={v} />
            {v.room && <VoiceWork key={v.room} room={v.room} online={v.online} />}
          </>
        )}
        {!v.online && (
          <p role="alert" className="text-center text-sm text-fail">
            {t("Connection lost. Your microphone is off.")}
          </p>
        )}
      </div>
      <footer className="space-y-3 border-t border-line px-6 pt-3 pb-5 narrow:px-3">
        {typing && <TypedTurn target={target} send={v.typeTurn} online={v.online} />}
        <div className="flex flex-wrap items-center justify-center gap-2">
          {ready && !checking && !live && <VoiceSample target={target} speed={v.speed} />}
          {(!typing || hasVoice) && (
            <Button
              kind="ghost"
              size="sm"
              icon={v.readBack ? Volume2 : VolumeX}
              className="aria-pressed:bg-accent-soft aria-pressed:text-accent-text"
              aria-pressed={v.readBack}
              onClick={v.togglePlayback}
            >
              {t("Read aloud")}
            </Button>
          )}
          {v.readBack && (!typing || hasVoice) && (
            <label className="flex items-center gap-1 text-sm text-fg2">
              {t("Next reply")}
              <select
                className="rounded-md border border-line bg-surface px-1 py-1 text-fg"
                value={v.speed}
                onChange={(e) => v.setSpeed(Number(e.target.value))}
              >
                {speeds.map((s) => (
                  <option key={s} value={s}>
                    {s}×
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
        {!typing && !checking && (available || live) && (
          <p className="text-center text-xs text-fg2">
            <ShieldCheck size={14} aria-hidden className="mr-1 inline" />
            {[
              note,
              privacy,
              live
                ? t("Chausar does not save this audio.")
                : consent?.keep
                  ? t("Recordings are saved.")
                  : t("Recordings are discarded."),
            ]
              .filter(Boolean)
              .join(" ")}
          </p>
        )}
        <div className="flex flex-wrap items-center justify-center gap-2">
          {(ready || off || (!pressed && hold && !typing)) && !checking && (
            <Button kind={!allowed ? "primary" : "plain"} disabled={!!v.writing} onClick={keyboard}>
              {hasVoice ? t("Type and listen") : t("Type without a mic")}
            </Button>
          )}
          {typing ? (
            <>
              {v.reading && (
                <Button size="sm" aria-keyshortcuts="Alt+I" icon={Square} onClick={v.interrupt}>
                  {t("Stop reading")}
                </Button>
              )}
              <Button kind="ghost" size="sm" onClick={resetAudio}>
                {t("Change audio")}
              </Button>
              <Button kind="danger" size="sm" icon={PhoneOff} onClick={end}>
                {t("End")}
              </Button>
            </>
          ) : hold && allowed ? (
            <div className="flex w-full flex-col items-center gap-2">
              {!ready && (
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <Button size="sm" kind="ghost" onClick={resetAudio}>
                    {t("Change audio")}
                  </Button>
                  {v.reading && (
                    <Button size="sm" icon={Square} onClick={v.interrupt}>
                      {t("Interrupt")}
                    </Button>
                  )}
                  <Button kind="danger" size="sm" icon={PhoneOff} onClick={end}>
                    {t("End")}
                  </Button>
                </div>
              )}
              {v.talkKey && (
                <p className="text-center text-xs text-fg2">
                  {t("This call only. Hold {key} to record. Release to send.", { key: v.talkKey })}
                </p>
              )}
              <HoldToTalk
                talkKey={v.talkKey}
                disabled={!allowed || checking || !!v.writing}
                active={pressed}
                begin={begin}
                release={v.release}
              />
            </div>
          ) : ready ? (
            allowed && (
              <Button
                kind="primary"
                size="lg"
                icon={Mic}
                disabled={checking || onDevice.isPending || normal.isPending}
                onClick={begin}
              >
                {t("Start talking")}
              </Button>
            )
          ) : (
            <>
              <Button
                size="lg"
                aria-keyshortcuts="Alt+M"
                icon={off ? Mic : MicOff}
                disabled={off && !allowed}
                onClick={off ? begin : v.mute}
              >
                {off ? t("Unmute") : t("Mute")}
              </Button>
              {v.reading && (
                <Button size="lg" aria-keyshortcuts="Alt+I" icon={Square} onClick={v.interrupt}>
                  {t("Interrupt")}
                </Button>
              )}
              {(live || off) && (
                <Button kind="ghost" onClick={resetAudio}>
                  {t("Change audio")}
                </Button>
              )}
              <Button kind="danger" size="lg" icon={PhoneOff} onClick={end}>
                {t("End")}
              </Button>
            </>
          )}
        </div>
      </footer>
    </>
  );
}
