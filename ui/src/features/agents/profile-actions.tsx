import { useState } from "react";
import type { Agent, Approval } from "@/contracts";
import { useAction, useCurrentServer, useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import { ProfilePortraitTarget } from "@/features/content/chat-asset-portrait";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting, confirm, toast } from "@/kit";
import { useAgentAccess, useOwner } from "@/shell/role";
import { Folders } from "./details";
import { MemberNotificationLevel } from "./member-notification-level";
import { agentName } from "./names";
import { Powers } from "./powers";
import { ProfilePortrait } from "./profile-portrait";
import { autonomyNotice } from "./words";
import { AccessChanges } from "../approvals/profile-review";

type Props = { approval: Approval; target: string; steps: string[]; increase: boolean };

export default function ProfileActions(props: Props) {
  const { target, approval } = props;
  const server = useCurrentServer();
  const ws = useWorkspace();
  const owner = useOwner();
  const access = useAgentAccess();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const allowed =
    owner === true &&
    !me.error &&
    me.data?.host_owner === true &&
    !me.data.device_id &&
    ws.id === approval.workspace_id &&
    ws.state === "active" &&
    access([target], "manage");
  const profile = useOp(
    "agents.get",
    { id: target },
    { enabled: allowed, topics: ["devices", "workspaces", "runs"] },
  );
  if (!allowed) return me.data ? <p>{t("Change this on the computer running Chausar.")}</p> : null;
  if (profile.error) return <ErrorNote error={profile.error} onRetry={() => void profile.refetch()} />;
  const agent = profile.data;
  if (!agent) return <Waiting rows={1} />;
  if (agent.id !== target || agent.workspace_id !== ws.id || agent.hidden || agent.state === "archived")
    return <p role="alert">{t("Agent settings are unavailable here.")}</p>;
  return (
    <Choices
      key={JSON.stringify([server.id, server.url, ws.id, target, approval.id, approval.facts.bound])}
      {...props}
      agent={agent}
    />
  );
}

function Choices({ agent, approval, steps, increase }: Props & { agent: Agent }) {
  const [ids, setIds] = useState<string[]>([]);
  const preferences = useHasAll([
    "agents.notification_preference",
    "agents.set_notification_preference",
    "agents.allow_profile_access",
  ]);
  const update = useAction("agents.update", { onSuccess: () => toast(t("Saved")) });
  const summary = "cursor-pointer py-1 font-medium";
  return (
    <div className="space-y-3 text-sm">
      {increase && <Grant agent={agent} approval={approval} />}
      {steps.includes("portrait") && (
        <ProfilePortraitTarget value={agent}>
          <ProfilePortrait
            agent={agent}
            ids={ids}
            onMade={(id) => setIds((prev) => [id, ...prev.filter((other) => id !== other)])}
          />
        </ProfilePortraitTarget>
      )}
      {steps.includes("personal_notifications") && preferences && (
        <details>
          <summary className={summary}>{t("My notifications")}</summary>
          <MemberNotificationLevel id={agent.id} workspace={agent.workspace_id} compact />
        </details>
      )}
      {steps.includes("further_access") && (
        <>
          <details>
            <summary className={summary}>{t("What it may do")}</summary>
            <Powers a={agent} compact />
          </details>
          <details>
            <summary className={summary}>{t("Folders it may use")}</summary>
            <Folders
              a={agent}
              save={(change) => update.mutate({ id: agent.id, ...change })}
              error={update.error?.message}
            />
          </details>
        </>
      )}
    </div>
  );
}

function Grant({ agent, approval }: { agent: Agent; approval: Approval }) {
  const supported = useHas("agents.allow_profile_access");
  const allow = useAction("agents.allow_profile_access", { quiet: true });
  const seen = approval.facts.bound;
  const input = approval.input;
  if (
    !supported ||
    !seen ||
    !input ||
    typeof input !== "object" ||
    !("changes" in input) ||
    !input.changes ||
    typeof input.changes !== "object"
  )
    return null;
  const requested = input.changes;
  // The engine re-derives the grant from the saved request. This comparison only
  // avoids suggesting an increase that is already in effect after a reload.
  const matches =
    (!("autonomy" in requested) || requested.autonomy == null || requested.autonomy === agent.autonomy) &&
    (!("network" in requested) || requested.network == null || requested.network === agent.network) &&
    (!("tools" in requested) ||
      requested.tools == null ||
      JSON.stringify(requested.tools) === JSON.stringify(agent.tools ?? []));
  if (matches) return <p role="status">{t("The reviewed access is in place.")}</p>;
  const review = async () => {
    const yes = await confirm({
      title: t("Let {name} do more?", { name: agentName(agent) }),
      about: (
        <>
          <AccessChanges approval={approval} />
          <span className="mt-2 block">{autonomyNotice()}</span>
          <span className="mt-2 block">{t("Pending requests still need their own answers.")}</span>
        </>
      ),
      action: t("Allow it"),
    });
    if (yes) allow.mutate({ id: agent.id, approval_id: approval.id, seen });
  };
  return (
    <div className="space-y-2">
      <Button
        busy={allow.isPending}
        disabled={allow.isSuccess || allow.error?.code === "conflict"}
        onClick={() => void review()}
      >
        {t("Review increased access")}
      </Button>
      {allow.error && <ErrorNote error={allow.error} />}
    </div>
  );
}
