import { type Agent, useHasAll, useOp, useStatus } from "@/engine";
import { AgentVoiceSelect } from "@/features/chat/voice-choices";
import { settingPath } from "@/features/settings/targets";
import { t } from "@/i18n";
import { ErrorNote, Section, Waiting } from "@/kit";
import { Link } from "@/shell/router";
import { OpeningPlans } from "./opening-plans";
import { AgentStartedChats } from "./agent-started-chats";
import { CommitAttribution } from "./commit-attribution";
import { DefaultBrowser } from "./default-browser";
import { EmailAccess } from "./email-access";
import { AgentNotifications } from "./notification-level";
import { ScriptAccess } from "./script-access";

export function AgentPreferences({
  agent,
  showNotifications = true,
}: {
  agent: Agent;
  showNotifications?: boolean;
}) {
  return (
    <>
      {showNotifications && <AgentNotifications agent={agent} />}
      <DefaultBrowser agent={agent} />
      <CommitAttribution agent={agent} />
      <AgentStartedChats agent={agent} />
      <OpeningPlans agent={agent} />
      <ReplyVoices archived={agent.state === "archived"} id={agent.id} />
      <ScriptAccess agent={agent} />
      <EmailAccess agent={agent} />
    </>
  );
}

function ReplyVoices({ id, archived }: { id: string; archived: boolean }) {
  const online = useStatus().state === "online";
  const hasLive = useHasAll(["voice.live_status", "voice.live", "voice.live_frames"]);
  const hasCalls = useHasAll(["voice.incoming_call_setting", "voice.configure_incoming_calls"]);
  const live = useOp("voice.live_status", {}, { enabled: online && hasLive, topics: ["connections"] });
  const calls = useOp(
    "voice.incoming_call_setting",
    {},
    { enabled: online && hasCalls, topics: ["agent_calls"] },
  );
  return (
    <Section title={t("Reply voices")}>
      <div className="space-y-3 text-sm">
        <p className="text-fg2">{t("Voice choices for this agent are saved on this device.")}</p>
        <AgentVoiceSelect agent={id} label={t("Local reply voice")} disabled={!online || archived} />
        {archived && <p className="text-fg2">{t("Restore this agent to change its reply voices.")}</p>}
        {hasLive && (
          <div className="space-y-1">
            <AgentVoiceSelect
              agent={id}
              label={t("OpenAI live reply voice")}
              voices={live.error || !online ? [] : (live.data?.voices ?? [])}
              disabled={archived || !online || !live.data?.connected || live.isFetching || !!live.error}
            />
            <p className="text-fg2">
              {t("Used only when you choose OpenAI live audio for a call. The call asks before using it.")}
            </p>
            {online && live.error && <ErrorNote error={live.error} onRetry={() => void live.refetch()} />}
            {online &&
              !live.error &&
              (live.data ? (
                !live.data.connected && (
                  <p className="text-fg2">
                    {t("Connect OpenAI in Voice mode to choose a live reply voice.")}
                  </p>
                )
              ) : (
                <Waiting />
              ))}
          </div>
        )}
        {hasCalls && (
          <div className="border-t border-line pt-3">
            <Link to={settingPath("incoming-agent-calls")} className="underline underline-offset-2">
              {t("Incoming agent calls in this workspace")}
            </Link>
            {online && calls.error ? (
              <ErrorNote error={calls.error} onRetry={() => void calls.refetch()} />
            ) : online && calls.data ? (
              <p className="text-fg2">
                {calls.data.enabled ? t("Workspace setting is on.") : t("Workspace setting is off.")}
              </p>
            ) : null}
          </div>
        )}
      </div>
    </Section>
  );
}
