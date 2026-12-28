import type { UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import type { Notify } from "@/contracts";
import { type Agent, type EngineError, useAction, useCurrentServer, useOp, useOperations } from "@/engine";
import { settingPath } from "@/features/settings/targets";
import { t } from "@/i18n";
import { Button, Choices, ErrorNote, Section, toast } from "@/kit";
import { useAgentAccess, useMay, useOwner } from "@/shell/role";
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
    about: "Silence desktop notices from this agent.",
  },
};

export function AgentNotifications({ agent }: { agent: Agent }) {
  const server = useCurrentServer();
  const owner = useOwner() === true;
  const may = useMay("agents.update");
  const access = useAgentAccess();
  if (!owner) return null;
  return (
    <NotificationEditor
      key={JSON.stringify([server.id, agent.workspace_id, agent.id])}
      agent={agent}
      allowed={may && access([agent.id], "manage")}
    />
  );
}

export async function reloadNotificationLevel(refetch: UseQueryResult<Agent, EngineError>["refetch"]) {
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
  const current = query.data ?? agent;
  const saved = current.notify ?? "needs_you";
  const update = useAction("agents.update", {
    quiet: true,
    onSuccess: async () => {
      await reloadNotificationLevel(query.refetch);
      edit(undefined);
    },
  });
  const schema = useOperations().data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const supported = !!schema?.properties?.expected_notify;
  const oldHost = !!schema && !supported;
  const archived = current.state === "archived";
  const busy = update.isPending || loadingSaved || query.isFetching;
  const stale = !update.isPending && !!draft && (draft.before !== saved || update.error?.code === "conflict");
  const readOnly = !allowed || !supported || archived || !!query.error;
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

  return (
    <Section title={t("When it may tell you")}>
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (!draft || draft.level === saved || readOnly || busy || stale) return;
          const input = { id: agent.id, notify: draft.level, expected_notify: draft.before };
          update.mutate(input, { onSuccess: () => toast(t("Saved")) });
        }}
      >
        <div className="-mx-2">
          <Choices<Notify>
            label={t("When it may tell you")}
            value={level}
            onChange={(level) => {
              if (readOnly || busy || stale) return;
              update.reset();
              edit(level === saved ? undefined : { before: saved, level });
            }}
            options={(Object.keys(notifyWords) as Notify[]).map((value) => ({
              value,
              label: t(notifyWords[value].title),
              hint: t(notifyWords[value].about),
              disabled: readOnly || busy || stale,
            }))}
          />
        </div>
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
        {archived ? (
          <p className="text-sm text-mute">{t("Restore this agent to change its notification level.")}</p>
        ) : oldHost ? (
          <p className="text-sm text-mute">
            {t("Update Chausar on the computer hosting this workspace before saving this edit.")}
          </p>
        ) : null}
        {query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
        {draft && !query.error && (
          <p className="text-sm">{t("Saved choice · {choice}", { choice: t(notifyWords[saved].title) })}</p>
        )}
        {stale ? (
          <div className="space-y-2">
            <p role="alert" className="text-sm font-medium">
              {t("The notification level changed elsewhere. Load the saved choice before editing again.")}
            </p>
            <Button size="sm" busy={loadingSaved} onClick={() => void loadSaved()}>
              {t("Load saved choice")}
            </Button>
          </div>
        ) : (
          <>
            {update.error && <ErrorNote error={update.error} />}
            {!readOnly && (
              <Button type="submit" size="sm" busy={update.isPending} disabled={busy || level === saved}>
                {t("Save notification level")}
              </Button>
            )}
          </>
        )}
      </form>
    </Section>
  );
}
