import type { UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import type { Notify } from "@/contracts";
import {
  type Agent,
  type EngineError,
  useAction,
  useCurrentServer,
  useOp,
  useOperations,
  useWorkspace,
} from "@/engine";
import { settingPath } from "@/features/settings/targets";
import { t } from "@/i18n";
import { Button, Choices, ErrorNote, Section, toast } from "@/kit";
import { useAgentAccess, useMay, useOwner } from "@/shell/role";
import { MemberNotificationLevel } from "./member-notification-level";
import { Link } from "@/shell/router";

export const notifyWords: Record<Notify, { title: string; about: string }> = {
  needs_you: {
    title: "Only when it needs me",
    about: "Questions, approvals, replies to review and work that needs help.",
  },
  everything: {
    title: "Whenever it finishes or needs me",
    about: "Also when a piece of work is done.",
  },
  nothing: {
    title: "Never",
    about: "Silence desktop notices from this agent. Choose another level and save to turn them back on.",
  },
};

export function AgentNotifications({ agent }: { agent: Agent }) {
  const server = useCurrentServer();
  const supportsPersonal = useOperations().data?.has("agents.allow_profile_access");
  const owner = useOwner() === true;
  const may = useMay("agents.update");
  const access = useAgentAccess();
  const allowed = may && access([agent.id], "manage");
  const workspace = useWorkspace().id;
  const reader = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (
    !owner ||
    !access([agent.id], "view") ||
    agent.workspace_id !== workspace ||
    reader.error ||
    (reader.data?.workspaces && !reader.data.workspaces.includes(workspace))
  )
    return null;
  return (
    <>
      <NotificationEditor
        key={JSON.stringify([
          server.id,
          server.url,
          reader.data?.device_id,
          agent.workspace_id,
          agent.id,
          allowed,
        ])}
        agent={agent}
        allowed={allowed}
      />
      {supportsPersonal &&
        reader.data?.host_owner &&
        !reader.data.device_id &&
        !agent.hidden &&
        agent.state !== "archived" && (
          <details key={JSON.stringify([server.id, server.url, workspace, agent.id])}>
            <summary className="cursor-pointer text-sm font-medium">{t("My notifications")}</summary>
            <MemberNotificationLevel id={agent.id} workspace={workspace} />
          </details>
        )}
    </>
  );
}

export async function reloadNotificationLevel<T>(refetch: UseQueryResult<T, EngineError>["refetch"]) {
  // Start a read after the click. An in-flight read may predate the conflict.
  let result = await refetch({ cancelRefetch: true });
  // A live event can start another read as this one settles. Follow it without
  // cancelling it so the editor only discards the draft after a settled success.
  while (result.isFetching) result = await refetch({ cancelRefetch: false });
  return result.isSuccess;
}

function NotificationEditor({ agent, allowed }: { agent: Agent; allowed: boolean }) {
  const [draft, edit] = useState<{ before: Notify; level: Notify }>();
  const [loadingSaved, setLoadingSaved] = useState(false);
  const query = useOp("agents.get", { id: agent.id });
  const mismatched =
    query.data && (query.data.id !== agent.id || query.data.workspace_id !== agent.workspace_id);
  const current = !mismatched && query.data ? query.data : agent;
  const saved = current.notify ?? "needs_you";
  const update = useAction("agents.update", {
    quiet: true,
    onSuccess: async () => {
      await reloadNotificationLevel(query.refetch);
      edit(undefined);
    },
  });
  const operations = useOperations();
  const schema = operations.data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const supported = !!operations.data?.has("agents.get") && !!schema?.properties?.expected_notify;
  const oldHost = !!operations.data && !operations.error && !supported;
  const archived = current.state === "archived";
  const busy = update.isPending || loadingSaved;
  const stale = !update.isPending && !!draft && (draft.before !== saved || update.error?.code === "conflict");
  const canEdit = allowed && supported && !operations.error && !archived;
  const readOnly = mismatched || !canEdit || !query.data || !!query.error;
  const recover = stale || (!!query.error && canEdit);
  const saveDisabled = readOnly || busy || query.isFetching || recover || !draft || draft.level === saved;
  const level = draft?.level ?? saved;

  const loadSaved = async () => {
    setLoadingSaved(true);
    try {
      if (await reloadNotificationLevel(query.refetch)) {
        edit(undefined);
        update.reset();
      }
    } finally {
      setLoadingSaved(false);
    }
  };

  if (mismatched) return <p role="alert">{t("Agent settings are unavailable here.")}</p>;
  return (
    <Section title={t("When it may tell you")}>
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (saveDisabled) return;
          const input = { id: agent.id, notify: draft.level, expected_notify: draft.before };
          update.mutate(input, { onSuccess: () => toast(t("Saved")) });
        }}
      >
        <p className="text-sm text-fg2">
          {t(
            "This choice is saved on this agent’s profile in the workspace. Device notice settings still apply.",
          )}
        </p>
        <p className="text-sm text-fg2">{t("Members who use the workspace default follow this choice.")}</p>
        <div className="-mx-2">
          <Choices<Notify>
            key={saved}
            label={t("When it may tell you")}
            value={query.error ? undefined : level}
            onChange={(level) => {
              if (readOnly || busy || recover) return;
              update.reset();
              edit(level === saved ? undefined : { before: saved, level });
            }}
            options={(Object.keys(notifyWords) as Notify[]).map((value) => ({
              value,
              label: t(notifyWords[value].title),
              hint: t(notifyWords[value].about),
              disabled: readOnly || busy || recover,
            }))}
          />
        </div>
        {archived ? (
          <p className="text-sm text-mute">{t("Restore this agent to change its notification level.")}</p>
        ) : !allowed ? (
          <p className="text-sm text-mute">
            {t("You need permission to manage this agent to change its notification level.")}
          </p>
        ) : oldHost ? (
          <p className="text-sm text-mute">
            {t("Update Chausar on the computer hosting this workspace before saving this edit.")}
          </p>
        ) : null}
        {operations.error && <ErrorNote error={operations.error} onRetry={() => void operations.refetch()} />}
        {query.error && (
          <ErrorNote error={query.error} onRetry={recover ? undefined : () => void query.refetch()} />
        )}
        {draft && !query.error && (
          <p className="text-sm">{t("Saved choice · {choice}", { choice: t(notifyWords[saved].title) })}</p>
        )}
        {stale ? (
          <p role="alert" className="text-sm font-medium">
            {t("The notification level changed elsewhere. Load the saved choice before editing again.")}
          </p>
        ) : (
          update.error && <ErrorNote error={update.error} />
        )}
        {/* Keep focus on the action when a failed save turns into a reload. */}
        {(recover || canEdit) && (
          <Button
            type={recover ? "button" : "submit"}
            size="sm"
            busy={busy}
            aria-disabled={(recover ? busy : saveDisabled) || undefined}
            onClick={recover ? () => void loadSaved() : undefined}
          >
            {recover ? t("Load saved choice") : t("Save notification level")}
          </Button>
        )}
        <p className="text-sm text-mute">
          {t(
            "Channel alert choices can change finished-reply notices. Never silences this agent in channels too.",
          )}
        </p>
        <p className="text-sm text-mute">
          {t("Pending approvals stay in Home and Approvals at every level.")}
        </p>
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
          <Link to="/approvals" className="underline underline-offset-2">
            {t("Open Approvals")}
          </Link>
          <Link to={settingPath("notices")} className="underline underline-offset-2">
            {t("Open device notice settings")}
          </Link>
        </div>
      </form>
    </Section>
  );
}
