/** Per-device voices are preferences only. Never save consent to live audio. */
import { useMemo, useState } from "react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { type Agent, type LiveVoiceStatus } from "@/contracts";
import { agentName } from "@/features/agents/names";
import { Button, store, useStore } from "@/kit";
import { t } from "@/i18n";
import { canSpeak, useVoices } from "./voice";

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
      remote: (id: string) => picks.get()[key(id, true)] || "marin",
      key,
    };
  }, [host, ws]);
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
  const { key } = useVoiceChoice();
  const choices = useStore(picks);
  useVoices();
  const available = localVoices();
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
              {agents.map((agent) => {
                const k = key(agent.id, live);
                const items = live
                  ? (options?.voices ?? []).map((v) => ({
                      value: v,
                      label: v[0]!.toUpperCase() + v.slice(1),
                    }))
                  : available.map((v) => ({ value: ident(v), label: v.name + " · " + v.lang }));
                return (
                  <label className="flex items-center justify-between gap-3" key={k}>
                    <span className="truncate">{agentName(agent)}</span>
                    <select
                      className="max-w-[65%] rounded-md border border-line-strong bg-surface p-1 text-sm"
                      value={choices[k] || (live ? "marin" : "")}
                      onChange={(e) => {
                        const value = e.target.value;
                        picks.set((old) => ({ ...old, [k]: value }));
                      }}
                    >
                      {!live && <option value="">{t("Match reply language")}</option>}
                      {items.map((item, i) => (
                        <option key={i} value={item.value}>
                          {item.label}
                        </option>
                      ))}
                    </select>
                  </label>
                );
              })}
              {!live && !available.length && (
                <p className="text-xs text-fg2">
                  {t("No installed voices found. Add a voice in your device settings.")}
                </p>
              )}
            </div>
          )}
        </details>
      )}
    </div>
  );
}
