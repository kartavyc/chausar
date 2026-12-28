/** Per-device voices are preferences only. Never save consent to live audio. */
import { useMemo, useState } from "react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { type Agent, type LiveVoiceStatus } from "@/contracts";
import { agentName } from "@/features/agents/names";
import { Button, store, useStore } from "@/kit";
import { t } from "@/i18n";
import { canSpeak, useVoices } from "./voice";

const defaultLiveVoice = "marin";
const picks = store<Record<string, string>>("chausar.voice.choices", {});
const localVoices = () => (canSpeak ? window.speechSynthesis.getVoices().filter((v) => v.localService) : []);
const ident = (v: SpeechSynthesisVoice) => JSON.stringify([v.voiceURI, v.name, v.lang]);

export function useVoiceChoice() {
  const host = useCurrentServer().id;
  const ws = useWorkspace().id;
  return useMemo(() => {
    const key = (id: string, online = false) => JSON.stringify([host, ws, id, online]);
    return {
      local: (id: string) => localVoices().find((v) => ident(v) === picks.get()[key(id)]),
      remote: (id: string, available: readonly string[]) => {
        const saved = picks.get()[key(id, true)] || defaultLiveVoice;
        if (available.includes(saved)) return saved;
        return available.includes(defaultLiveVoice) ? defaultLiveVoice : available[0];
      },
      key,
    };
  }, [host, ws]);
}

/** Voice mode, the message reader and the agent profile share the same device choices. */
export function AgentVoiceSelect({
  agent,
  label,
  voices,
  disabled,
}: {
  agent: string;
  label: string;
  voices?: readonly string[];
  disabled?: boolean;
}) {
  const { key, remote } = useVoiceChoice();
  const live = voices !== undefined;
  const id = key(agent, live);
  const saved = useStore(picks, (choices) => choices[id]);
  const local = useVoices().filter((v) => v.localService);
  const items = live
    ? voices.map((v) => ({ value: v, label: v.charAt(0).toUpperCase() + v.slice(1) }))
    : local.map((v) => ({ value: ident(v), label: v.name + " · " + v.lang }));
  const noLiveOptions = live && !items.length;
  const missing = !!saved && !noLiveOptions && !items.some((item) => item.value === saved);
  return (
    <div>
      <label className="flex flex-wrap items-center justify-between gap-2">
        <span>{label}</span>
        <select
          className="max-w-full rounded-md border border-line-strong bg-surface p-1 text-sm"
          value={noLiveOptions ? "" : saved || (live ? (remote(agent, voices) ?? "") : "")}
          disabled={disabled || noLiveOptions || (!live && !items.length && !saved)}
          onChange={(e) => {
            const value = e.target.value;
            picks.set((old) => ({ ...old, [id]: value }));
          }}
        >
          {!live && <option value="">{t("Match reply language")}</option>}
          {noLiveOptions && <option value="">{t("Unavailable")}</option>}
          {missing && (
            <option value={saved} disabled>
              {t("Saved voice unavailable")}
            </option>
          )}
          {items.map((item) => (
            <option key={item.value} value={item.value}>
              {item.label}
            </option>
          ))}
        </select>
      </label>
      {!live && !items.length && (
        <p className="mt-1 text-xs text-fg2">
          {t("No installed voices found. Add a voice in your device settings.")}
        </p>
      )}
      {!live && missing && items.length > 0 && (
        <p className="mt-1 text-xs text-fg2">
          {t("Playback matches the reply language while the saved voice is unavailable.")}
        </p>
      )}
      {live && missing && items.length > 0 && (
        <p className="mt-1 text-xs text-fg2">
          {t("Playback uses the default live voice while the saved voice is unavailable.")}
        </p>
      )}
    </div>
  );
}

export const liveDisclosure = () =>
  t(
    "Sends speech and replies to OpenAI for audio processing. AI-generated voice. About US$0.017 per minute of input. Output and chat cost extra.",
  );

export function VoiceChoices({
  agents,
  live,
  options,
  choose,
  connect,
}: {
  agents: Agent[];
  live: boolean;
  options?: LiveVoiceStatus;
  choose: (v: boolean) => void;
  connect: () => void;
}) {
  const [expanded, expand] = useState(false);
  return (
    <div className="w-full max-w-md space-y-2 text-sm">
      {options && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line p-3">
          <div className="flex items-center gap-2">
            <span className="font-medium">{t("OpenAI live audio")}</span>
            <span
              className={
                live
                  ? "rounded bg-accent-soft px-2 py-0.5 text-accent-text"
                  : "rounded bg-wash px-2 py-0.5 text-fg2"
              }
            >
              {live ? t("On") : t("Off")}
            </span>
          </div>
          {!live && <p className="text-sm text-fg2">{liveDisclosure()}</p>}
          <div>
            {options.connected ? (
              <Button size="sm" kind="plain" aria-pressed={live} onClick={() => choose(!live)}>
                {live ? t("Turn off live audio") : t("Use for this call")}
              </Button>
            ) : (
              <Button size="sm" onClick={connect}>
                {t("Connect OpenAI")}
              </Button>
            )}
          </div>
        </div>
      )}
      {agents.length > 0 && (
        <details
          className="rounded-lg border border-line px-3 py-2"
          onToggle={(e) => expand(e.currentTarget.open)}
        >
          <summary className="cursor-pointer font-medium">{t("Voices by agent")}</summary>
          {expanded && (
            <div className="mt-2 space-y-2">
              <p className="text-xs text-fg2">
                {live ? t("OpenAI voices saved on this device.") : t("Local voices saved on this device.")}
              </p>
              {agents.map((agent) => (
                <AgentVoiceSelect
                  key={agent.id}
                  agent={agent.id}
                  label={agentName(agent)}
                  voices={live ? (options?.voices ?? []) : undefined}
                  disabled={live && !options?.connected}
                />
              ))}
            </div>
          )}
        </details>
      )}
    </div>
  );
}
