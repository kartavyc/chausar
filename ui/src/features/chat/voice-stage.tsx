import {
  ArrowLeft,
  AudioLines,
  Cloud,
  Headphones,
  Laptop,
  Mic,
  MicOff,
  SlidersHorizontal,
  Volume2,
  X,
} from "lucide-react";
import { t } from "@/i18n";
import { Dialog as D } from "radix-ui";
import { Button, IconButton, cx } from "@/kit";
import { useWorkspace } from "@/engine";
import { Face } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { go } from "@/shell/router";
import { Audience } from "./audience";
import { canRecord } from "./voice";
import type { useVoiceCall, VoiceTarget } from "./voice-call";
import { turnHint } from "./voice-input";
import { Signal } from "./voice-transcript";

type Call = ReturnType<typeof useVoiceCall>;

export function VoiceHeader({
  target,
  room,
  end,
  ready,
  canChangeWorkspace,
  settings,
  toggle,
  checking,
}: {
  target: VoiceTarget;
  room?: string;
  end: () => void;
  ready: boolean;
  canChangeWorkspace: boolean;
  settings: boolean;
  toggle: () => void;
  checking: boolean;
}) {
  const ws = useWorkspace();
  const agents = target.recipients.map((a) => agentName(a)).join(", ");
  return (
    <header className="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 border-b border-line px-6 py-3 narrow:gap-x-2 narrow:px-3 narrow:py-2">
      <div className="row-span-2 narrow:row-span-1">
        {target.recipients.length === 1 ? (
          <Face agent={target.recipients[0]} size={38} />
        ) : (
          <AudioLines className="shrink-0 text-accent-text" aria-hidden size={24} />
        )}
      </div>
      <div className="col-start-2 row-start-1 min-w-0">
        <D.Title className={agents ? "sr-only" : "font-semibold"}>{t("Voice mode")}</D.Title>
        {agents && (
          <p className="truncate font-semibold" title={agents}>
            {agents}
          </p>
        )}
      </div>
      <div className="col-start-2 row-start-2 min-w-0 narrow:col-span-full">
        {canChangeWorkspace ? <Audience /> : <p className="truncate text-xs text-fg2">{ws.name}</p>}
      </div>
      <div className="col-start-3 row-span-2 row-start-1 flex items-center gap-2 narrow:row-span-1">
        {ready && canRecord && (
          <Button
            size="sm"
            kind="ghost"
            icon={settings ? ArrowLeft : SlidersHorizontal}
            aria-expanded={settings}
            disabled={checking}
            className="aria-expanded:bg-accent-soft aria-expanded:text-accent-text"
            onClick={toggle}
          >
            {settings ? t("Back to call") : t("Audio settings")}
          </Button>
        )}
        {room && !ready && (
          <Button
            kind="ghost"
            size="sm"
            onClick={() => {
              end();
              if (target.incoming) target.incoming.openChat();
              else if (!target.conversationId) go("/chat/" + room);
            }}
          >
            {t("Open chat")}
          </Button>
        )}
        <D.Close asChild>
          <IconButton icon={X} label={t("Close")} plainTip />
        </D.Close>
      </div>
    </header>
  );
}

export function VoiceStage({
  voice: v,
  mode,
  remote,
  checking,
  settings,
  loading,
  allowed,
  hasVoice,
}: {
  voice: Call;
  mode: string;
  remote: boolean;
  checking: boolean;
  settings: boolean;
  loading: boolean;
  allowed: boolean;
  hasVoice: boolean;
}) {
  const ready = v.capture === "ready";
  const typing = v.capture === "typing";
  const off = v.capture === "muted";
  const started = v.capture === "hearing" || v.capture === "listening";
  const welcome = ready && allowed && !settings;
  const status = checking
    ? t("Testing microphone")
    : ready && !allowed
      ? loading
        ? t("Loading")
        : t("Set up voice mode")
      : typing && !hasVoice
        ? t("Keyboard mode")
        : v.state;
  const hint = typing
    ? hasVoice
      ? t("Microphone off. Only device voices can read replies.")
      : t("Microphone off. No device voice is available. Read replies below.")
    : v.nameFirst && !checking && allowed && !off
      ? ready
        ? t(
            "For this call, say “Hey” and one agent’s full name before each sentence. All speech is transcribed. Everyone in the chat can read the messages.",
          )
        : v.speaking
          ? t("Say “pause reading” or start a new request with “Hey” and the agent’s name.")
          : t("Start each request with “Hey” and the agent’s full name.")
      : turnHint({
          checking,
          ready,
          allowed,
          hold: v.settings.hold,
          pressed: started || v.capture === "starting",
          hasChat: !!v.room,
          speaking: !!v.speaking,
          off,
        });
  const ModeIcon = remote ? Cloud : Laptop;
  const Icon = v.speaking
    ? Volume2
    : typing || off || (ready && !allowed && !checking)
      ? MicOff
      : v.capture === "idle"
        ? Headphones
        : Mic;
  return (
    <div
      className={cx(
        "flex gap-3",
        welcome
          ? "flex-col items-center text-center"
          : "w-full items-center rounded-lg bg-wash px-4 py-3 narrow:px-3",
      )}
    >
      <span
        className={cx(
          "grid shrink-0 place-items-center rounded-full",
          welcome ? "mb-1 size-20 bg-accent-soft" : "size-9 bg-surface",
          welcome || started || v.speaking || checking ? "text-accent-text" : "text-fg2",
        )}
      >
        <Icon size={welcome ? 36 : 19} strokeWidth={1.7} aria-hidden />
      </span>
      <div className="min-w-0 flex-1 space-y-1">
        <div className={cx("flex flex-wrap items-center gap-x-3 gap-y-1", welcome && "flex-col")}>
          {!typing && !checking && (!ready || allowed) && (
            <span
              className={cx(
                "inline-flex items-center gap-1.5 text-sm font-medium",
                remote ? "text-fg" : "text-accent-text",
                !welcome && "order-last",
              )}
            >
              <ModeIcon size={16} aria-hidden />
              {mode}
            </span>
          )}
          <h2 role="status" className={cx("font-semibold", welcome ? "text-2xl tracking-tight" : "text-lg")}>
            {status}
          </h2>
        </div>
        <p className="text-sm text-fg2">
          {ready && !allowed && !loading && !checking && !settings && v.online && canRecord
            ? t("The microphone is off. Type now or set up speech.")
            : hint}
        </p>
      </div>
      {started && <Signal levels={v.levels} />}
    </div>
  );
}
