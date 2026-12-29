import { MoreAction, type ComposerMore } from "./composer-more";
import { AudioLines, Mic, MicOff, PhoneOff, Play, ShieldCheck, Square, Volume2, VolumeX } from "lucide-react";
import { Dialog as D } from "radix-ui";
import { type ReactNode, type RefObject, useCallback, useLayoutEffect, useState } from "react";
import { useOwner } from "@/shell/role";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { VoiceSample, VoiceWork, TypedTurn } from "./voice-controls";
import { Transcript } from "./voice-transcript";
import { VoiceHeader, VoiceStage } from "./voice-stage";
import { hasContents } from "./drafts";
import { t } from "@/i18n";
import { Button, cx, store, useStore } from "@/kit";
import { stopMessagePlayback, canHear, canRecord, useVoices, useLatest, canSpeak } from "./voice";
import { useVoiceCall, type VoiceTarget } from "./voice-call";
import { MicHelp } from "../settings/media-access";
import { DictationLanguage } from "./speech-language";
import { VoiceSetup } from "./voice-setup";
import { HoldToTalk } from "./voice-hold";
import { useVoiceSharing } from "./voice-sharing";
import { VoiceInput, speeds } from "./voice-input";
import { VoiceChoices, liveDisclosure } from "./voice-choices";
import { openPanel } from "@/shell/panel";

const openStudio = store<{ owner?: symbol }>(null, {});

/** A window can show one Voice studio, even while it is waiting for call pickup. */
export function useVoiceStudioSlot() {
  const [id] = useState(() => Symbol());
  const owner = useStore(openStudio, (s) => s.owner);
  const release = useCallback(() => {
    if (openStudio.get().owner === id) openStudio.set({});
  }, [id]);
  useLayoutEffect(() => release, [release]);
  return {
    held: owner === id,
    busy: owner !== undefined && owner !== id,
    take: () => {
      if (openStudio.get().owner !== undefined) return false;
      openStudio.set({ owner: id });
      return true;
    },
    release,
  };
}

export function VoiceMode({
  more,
  disabled,
  onVisible,
  ...target
}: VoiceTarget & { more?: ComposerMore; disabled: boolean; onVisible?: (value: boolean) => void }) {
  const slot = useVoiceStudioSlot();
  const setOpen = (value: boolean) => {
    if (value && !slot.take()) return;
    if (!value) slot.release();
    onVisible?.(value);
  };
  return (
    <VoiceDialog open={slot.held} onOpenChange={setOpen} target={target} returnTo={more?.trigger}>
      <MoreAction
        more={more}
        slot="voice"
        icon={AudioLines}
        label={t("Voice mode")}
        hint={t("Talk and hear replies aloud")}
        disabled={disabled || slot.busy}
        onSelect={() => setOpen(true)}
      >
        <D.Trigger asChild>
          <Button
            kind="ghost"
            aria-label={t("Voice mode")}
            title={t("Voice mode")}
            disabled={disabled || slot.busy}
            className="w-8 rounded-full! bg-inner px-0! text-sm touch:h-10 touch:w-10 @max-[38rem]/controls:bg-accent-soft! @max-[38rem]/controls:text-accent-text! @min-[38rem]/controls:w-auto! @min-[38rem]/controls:px-3!"
          >
            <AudioLines size={17} strokeWidth={1.75} aria-hidden />
            <span className="hidden @min-[38rem]/controls:inline">{t("Voice mode")}</span>
          </Button>
        </D.Trigger>
      </MoreAction>
    </VoiceDialog>
  );
}

export function VoiceDialog({
  returnTo,
  open,
  onOpenChange,
  target,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  target: VoiceTarget;
  returnTo?: RefObject<HTMLButtonElement | null>;
  children?: ReactNode;
}) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  useLayoutEffect(() => {
    if (open) stopMessagePlayback();
  }, [open]);
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      {children}
      {open && (
        <D.Portal>
          <D.Overlay className="anim-fade fixed inset-0 z-40 bg-scrim" />
          <D.Content
            aria-describedby={undefined}
            onOpenAutoFocus={(event) => {
              // An opening key must never activate a call button.
              if (event.target instanceof HTMLElement) {
                event.preventDefault();
                event.target.focus();
              }
            }}
            onCloseAutoFocus={(event) => {
              if (returnTo?.current?.isConnected) {
                event.preventDefault();
                returnTo.current.focus();
                return;
              }
              if (!target.incoming) return;
              event.preventDefault();
              document.getElementById("main")?.focus();
            }}
            className="fixed left-1/2 top-1/2 z-40 flex h-[min(44rem,calc(100dvh-3rem))] w-[min(44rem,calc(100vw-2rem))] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-line bg-surface text-fg shadow-lift outline-none narrow:h-dvh narrow:w-full narrow:rounded-none"
          >
            <Studio key={server.id + ":" + ws.id} target={target} close={() => onOpenChange(false)} />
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
  // A name learned mid-call cannot take over a spoken request.
  const [nameFirst, setNameFirst] = useState(false);
  const target = start.home || nameFirst ? start : current;
  const [live, setLive] = useState(false);
  const owner = useOwner();
  const options = useOp("voice.live_status", {}, { enabled: owner === true, topics: ["connections"] });
  const liveOptions = owner && !options.error ? options.data : undefined;
  const v = useVoiceCall(target, live, nameFirst, liveOptions?.connected ? liveOptions.voices : undefined);
  const sharing = useVoiceSharing(target, owner === true);
  const [checking, setChecking] = useState(false);
  const [settings, setSettings] = useState(false);
  const { hold } = v.settings;
  const pressed = v.capture === "starting" || v.capture === "listening" || v.capture === "hearing";
  useVoices();
  const hasVoice = canSpeak && speechSynthesis.getVoices().some((v) => v.localService);
  const server = useCurrentServer();
  const host = new URL(server.url).hostname;
  const local =
    (server.url === window.__CHAUSAR__?.url || server.url === window.location.origin) &&
    /^(localhost|127\.0\.0\.1|\[::1\])$/.test(host);
  const onDevice = useOp("voice.local_status", {});
  const normal = useOp("voice.status", {});
  useLayoutEffect(() => {
    if (start.home && !owner) close();
  }, [start, owner, close]);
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
    sharing.choose(undefined);
    setLive(false);
    v.keyboard();
  };
  const off = v.capture === "muted";
  const denied = (live || consent?.listen === "openai") && !owner;
  const available = live ? liveOptions?.connected : canHear(consent, v.language);
  const allowed =
    !onDevice.isPending && !normal.isPending && !!consent && canRecord && available && v.online && !denied;
  const begin = () => {
    if (!typing && consent && allowed && !checking) {
      lock({ settings: consent, personal });
      void v.begin(consent, personal, sharing.permission);
    }
  };
  const end = () => {
    v.stop();
    close();
  };
  const resetAudio = () => {
    v.reset();
    sharing.choose(undefined);
    lock(undefined);
    setLive(false);
    chooseSettings(false);
    setSettings(true);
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
        e.keyCode === 229 ||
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
  const hasDraft = useStore(target.source, (draft) => hasContents({ ...draft, text: draft.text.trim() }));
  const mode = live
    ? t("OpenAI live audio")
    : consent?.listen === "openai"
      ? t("OpenAI transcription")
      : local
        ? t("On-device transcription")
        : t("Server transcription");
  const note = !local ? t("Audio goes to {host} for transcription.", { host }) : "";
  const privacy = live
    ? liveDisclosure()
    : consent?.listen === "openai"
      ? t("OpenAI transcribes your voice. Charges apply.")
      : "";
  const problem = v.error || (!typing && (onDevice.error?.message || (!personal && normal.error?.message)));
  const loading = onDevice.isPending || normal.isPending;
  const needsSetup = !loading && !denied && !live && !available;
  const welcome = ready && allowed && !settings;
  const playback = live || hasVoice || !!v.reading;
  return (
    <>
      <VoiceHeader
        target={target}
        room={v.room}
        end={end}
        ready={ready}
        canChangeWorkspace={!target.incoming && (ready || typing || off)}
        settings={settings}
        toggle={() => setSettings(!settings)}
        checking={checking}
      />
      <div
        key={ready ? (settings ? "settings" : "start") : "call"}
        className={cx(
          "flex min-h-0 flex-1 flex-col overflow-auto px-6 py-4 narrow:px-3 narrow:py-2",
          welcome && "items-center",
        )}
      >
        <div className={cx("w-full shrink-0", welcome && "mt-auto")}>
          <VoiceStage
            voice={v}
            mode={mode}
            remote={!local || live || !!sharing.approved || consent?.listen === "openai"}
            checking={checking}
            settings={settings}
            loading={loading}
            allowed={!!allowed}
            hasVoice={hasVoice}
          />
          {hasDraft && (ready || typing) && (
            <p className="mt-3 text-center text-sm text-fg2">
              {welcome && <>{t("Your spoken words appear as text in chat.")} </>}
              {t("Your draft and attachments stay in the composer.")}
            </p>
          )}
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
        {v.unspoken && (
          <p aria-live="polite" className="break-words pt-3 text-center text-sm text-fg2">
            {v.unspoken}
          </p>
        )}
        {ready ? (
          <div
            className={cx(
              "mx-auto flex w-full max-w-md shrink-0 flex-col items-center gap-4 py-4 narrow:gap-2 narrow:py-2",
              welcome && "mb-auto",
            )}
          >
            {canRecord && ((settings && !live) || needsSetup) && (
              <div className="w-full text-sm">
                <DictationLanguage disabled={checking} value={v.language} choose={v.setLanguage} />
              </div>
            )}
            {!canRecord ? (
              <p>{t("This browser cannot use a microphone.")}</p>
            ) : loading ? null : denied ? (
              <p>{t("Only the owner can send voice to OpenAI.")}</p>
            ) : needsSetup ? (
              consent?.ready && !consent.hindi ? (
                <p className="text-sm text-fg2">
                  {t("For now, Chausar’s on-device transcription supports English only.")}
                </p>
              ) : (
                <VoiceSetup call={v} checking={checking} />
              )
            ) : null}
            {canRecord && (settings || allowed) && (
              <VoiceInput
                nameFirst={nameFirst}
                setNameFirst={setNameFirst}
                canName={start.recipients.length === 1 || (!!v.room && start.recipients.length > 0)}
                talkKey={v.talkKey}
                setKey={v.setKey}
                showDevices={settings}
                settings={v.settings}
                change={v.change}
                checking={checking}
                setChecking={setChecking}
              />
            )}
            {canRecord && settings && (
              <VoiceChoices
                agents={target.recipients}
                live={live}
                options={liveOptions}
                choose={setLive}
                connect={() => {
                  end();
                  openPanel("connector", "openai");
                }}
              />
            )}
            {canRecord && sharing.available && (
              <label className="flex w-full items-start gap-2 rounded-lg border border-line p-3 text-sm wrap-anywhere">
                <input
                  type="checkbox"
                  className="mt-1"
                  disabled={checking}
                  checked={!!sharing.approved}
                  onChange={(e) =>
                    sharing.choose(e.target.checked ? (sharing.available ?? undefined) : undefined)
                  }
                />
                <span>
                  {t("Send audio with each transcript to {provider} ({model}) for this call", {
                    provider: sharing.available.provider_name,
                    model: sharing.available.model,
                  })}
                  <span className="mt-1 block text-xs text-fg2">
                    {t("The provider may retain audio and charge extra. Only text stays in chat.")}
                  </span>
                </span>
              </label>
            )}
            {welcome && (
              <div className="space-y-3 text-center text-sm text-fg2">
                {!hold && <p>{t("Say “pause reading”, “resume reading” or “mute microphone”.")}</p>}
                <details>
                  <summary className="mx-auto w-fit cursor-pointer rounded px-2 py-1 hover:bg-hover">
                    {t("Keyboard shortcuts")}
                  </summary>
                  {hold
                    ? t("Alt + I to interrupt. Esc to end.")
                    : t("Alt + M to mute or unmute. Alt + I to interrupt. Esc to end.")}
                </details>
              </div>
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
      <footer className="space-y-3 border-t border-line px-6 py-4 narrow:space-y-2 narrow:px-3 narrow:py-2">
        {typing && <TypedTurn target={target} send={v.typeTurn} online={v.online} />}
        {playback && (
          <div className="flex flex-wrap items-center justify-center gap-2">
            {ready && !checking && !live && <VoiceSample target={target} speed={v.speed} />}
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
            {v.canResume && (
              <Button size="sm" icon={Play} onClick={v.resume}>
                {t("Resume reading")}
              </Button>
            )}
            {v.readBack && (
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
        )}
        {!typing && !checking && (available || live) && (
          <p className="mx-auto max-w-xl text-center text-sm text-fg2 wrap-anywhere">
            <ShieldCheck size={14} aria-hidden className="mr-1 inline" />
            {[
              note,
              privacy,
              sharing.approved &&
                t("Voice messages also go to {provider} as audio.", {
                  provider: sharing.approved.provider_name,
                }),
              live || (sharing.approved && !consent?.keep)
                ? t("Chausar does not save this audio.")
                : consent?.keep
                  ? t("Recordings are saved.")
                  : t("Recordings are discarded."),
            ]
              .filter(Boolean)
              .join(" ")}
            {!ready && sharing.approved && (
              <button
                type="button"
                className="ms-1 rounded text-accent-text underline"
                onClick={() => sharing.choose(undefined)}
              >
                {t("Send only transcripts to {model} from now on", { model: sharing.approved.model })}
              </button>
            )}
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
              <Button kind="ghost" onClick={resetAudio}>
                {t("Change audio")}
              </Button>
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
