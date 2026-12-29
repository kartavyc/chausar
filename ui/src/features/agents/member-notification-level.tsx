import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { opQuery, useAction, useEngine, type EngineError, type Output } from "@/engine";
import { settingPath } from "@/features/settings/targets";
import { t } from "@/i18n";
import { Button, Choices, ErrorNote, Section, Waiting, toast } from "@/kit";
import { Link } from "@/shell/router";
import { readNoticePreference, saveNoticePreference } from "./member-notice-access";
import { notifyWords, reloadNotificationLevel } from "./notification-level";

type Preference = Output<typeof readNoticePreference>;
type Mode = Preference["mode"];
type Draft = { mode: Mode; revision: string };

export function MemberNotificationLevel({
  id,
  workspace,
  compact,
}: {
  id: string;
  workspace: string;
  compact?: boolean;
}) {
  const [draft, edit] = useState<Draft>();
  const [loadingSaved, setLoadingSaved] = useState(false);
  const engine = useEngine();
  const client = useQueryClient();
  const options = opQuery(engine, workspace, readNoticePreference, { id }, [
    "devices",
    "workspaces",
    "agents",
  ]);
  // Another window can save a personal preference without a shared event.
  const query = useQuery<Preference, EngineError>({ ...options, refetchOnMount: "always" });
  function refreshNotices() {
    void client.invalidateQueries({ queryKey: ["notices.list", workspace] });
    void client.invalidateQueries({ queryKey: ["runs.notices", workspace] });
    void client.invalidateQueries({ queryKey: ["agents.list", workspace] });
  }
  const update = useAction(saveNoticePreference, {
    quiet: true,
    onSuccess: async () => {
      refreshNotices();
      await client.invalidateQueries({ queryKey: options.queryKey, exact: true });
      edit(undefined);
    },
  });
  const denied = update.error && ["denied", "not_found", "auth_required"].includes(update.error.code);
  const saved = query.isFetchedAfterMount && !query.error && !denied ? query.data : undefined;
  const busy = update.isPending || loadingSaved;
  const stale =
    !update.isPending &&
    !!draft &&
    (update.error?.code === "conflict" || (!!saved && draft.revision !== saved.revision));
  const recover = stale || !!query.error || !!update.error;
  const saveDisabled = busy || query.isFetching || recover || !saved || !draft || draft.mode === saved.mode;

  async function loadSaved() {
    if (busy || query.isFetching) return;
    setLoadingSaved(true);
    try {
      if (await reloadNotificationLevel(query.refetch)) {
        edit(undefined);
        update.reset();
        refreshNotices();
      }
    } finally {
      setLoadingSaved(false);
    }
  }

  return (
    <Section title={t("Your notices from this agent")}>
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (saveDisabled) return;
          update.mutate(
            { id, mode: draft.mode, revision: draft.revision },
            { onSuccess: () => toast(t("Saved")) },
          );
        }}
      >
        <p className="text-sm text-fg2">
          {t(
            "This preference applies to your notices in this workspace. Device notice settings still apply.",
          )}
        </p>
        {saved && (
          <>
            <div className="space-y-1 text-sm" aria-live="polite">
              <p>
                {t("Workspace default · {choice}", { choice: t(notifyWords[saved.default_notify].title) })}
              </p>
              <p>
                {t("Your current level · {choice}", { choice: t(notifyWords[saved.effective_notify].title) })}
              </p>
            </div>
            <div className="-mx-2">
              <Choices<Mode>
                key={draft?.revision ?? saved.revision}
                label={t("Your notice preference")}
                value={draft?.mode ?? saved.mode}
                onChange={(mode) => {
                  if (busy || recover) return;
                  edit(mode === saved.mode ? undefined : { mode, revision: saved.revision });
                }}
                options={[
                  {
                    value: "inherit",
                    label: t("Use workspace default"),
                    hint: t("Follow the default set on this agent’s profile."),
                    disabled: busy || recover,
                  },
                  ...(Object.keys(notifyWords) as Exclude<Mode, "inherit">[]).map((value) => ({
                    value,
                    label: t(notifyWords[value].title),
                    hint: t(notifyWords[value].about),
                    disabled: busy || recover,
                  })),
                ]}
              />
            </div>
          </>
        )}
        {!saved && !recover && <Waiting rows={2} />}
        {query.error && <ErrorNote error={query.error} />}
        {stale ? (
          <p role="alert" className="text-sm font-medium">
            {t(
              "Your notice preference or the workspace default changed. Reload the saved preference before editing again.",
            )}
          </p>
        ) : (
          update.error && <ErrorNote error={update.error} />
        )}
        {(saved || recover) && (
          <Button
            type={recover ? "button" : "submit"}
            size="sm"
            busy={busy}
            aria-disabled={(recover ? busy || query.isFetching : saveDisabled) || undefined}
            onClick={recover ? () => void loadSaved() : undefined}
          >
            {recover ? t("Reload saved preference") : t("Save my notice preference")}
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
        {!compact && (
          <Link to={settingPath("notices")} className="text-sm underline underline-offset-2">
            {t("Open device notice settings")}
          </Link>
        )}
      </form>
    </Section>
  );
}
