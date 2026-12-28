import { type Agent, type AgentUpdate, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Choices, Section } from "@/kit";

const modes = ["off", "chat", "chat_and_check_ins"] as const;
type Mode = (typeof modes)[number];
type Grant = { mode: Mode; revision: string };

type Props = {
  agent: Agent & { management?: Grant };
  save: ((edit: AgentUpdate & { management: Grant }, more: string[]) => void) | null;
};

export function Management({ agent, save }: Props) {
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const grant = agent.management;
  // An older server has no such setting. Never send it an edit it cannot apply.
  if (!grant || !modes.includes(grant.mode) || typeof grant.revision !== "string") return null;
  const host =
    online && !me.error && me.data?.role === "owner" && me.data.host_owner === true && !me.data.device_id;
  const labels = {
    off: t("Off"),
    chat: t("Only in your direct chats on this computer"),
    chat_and_check_ins: t("In your direct chats on this computer and your recurring check-ins"),
  };
  const title = t("Manage other agents");
  return (
    <Section title={title}>
      <p className="mb-2 text-sm text-fg2">
        {t(
          "Choose when this agent can view other profiles, add agents or change how they work. Tool limits and approvals still apply. Webhooks and background helpers cannot manage agents.",
        )}
      </p>
      {host && save && agent.state !== "archived" ? (
        <Choices<Mode>
          label={title}
          value={grant.mode}
          options={modes.map((value) => ({ value, label: labels[value] }))}
          onChange={(mode) => {
            if (mode === grant.mode) return;
            const more = modes.indexOf(mode) > modes.indexOf(grant.mode);
            save(
              { id: agent.id, management: { mode, revision: grant.revision } },
              more ? [t("Manage other agents"), labels[mode]] : [],
            );
          }}
        />
      ) : (
        <p className="text-sm">{labels[grant.mode]}</p>
      )}
      {online && !me.error && me.data?.role === "owner" && !host && (
        <p className="mt-2 text-sm text-mute">{t("Change this on the computer running Chausar.")}</p>
      )}
    </Section>
  );
}
