import { useState } from "react";
import { type Agent, useAction, useHas, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, Section, Select, toast } from "@/kit";
import { Link } from "@/shell/router";
import { useTabProfiles } from "@/features/browser/profile-label";
import { allowsTool } from "./tool-access";

/** Owner only. The choice affects a new tab without an explicit profile, never a grant. */
export function DefaultBrowser({ agent }: { agent: Agent }) {
  const supported = useHasAll(["browser.profile_default", "browser.profiles"]);
  const writable = useHas("browser.profile_default_set");
  const workspace = useWorkspace();
  if (!supported) return null;
  return (
    <Section
      title={t("Browser profile")}
      aside={
        <Link to="/settings/browser" className="underline underline-offset-2">
          {t("Manage profiles")}
        </Link>
      }
    >
      <ProfileChoice
        key={workspace.id + "/" + agent.id}
        agent={agent.id}
        archived={agent.state === "archived"}
        writable={writable}
        browserTool={allowsTool(agent, "browser.open")}
      />
    </Section>
  );
}

function ProfileChoice({
  agent,
  archived,
  writable,
  browserTool,
}: {
  agent: string;
  archived: boolean;
  writable: boolean;
  browserTool: boolean;
}) {
  const online = useStatus().state === "online";
  const profiles = useTabProfiles();
  const current = useOp("browser.profile_default", { agent }, { topics: ["browser_profiles"] });
  const [draft, select] = useState<{ choice: string; expected: string }>();
  const refresh = () => Promise.all([current.refetch(), profiles.query.refetch()]);
  const save = useAction("browser.profile_default_set", {
    quiet: true,
    onSuccess: async () => {
      await refresh();
    },
  });
  if (!online)
    return <p className="text-sm text-mute">{t("Reconnect to check this agent’s browser profile.")}</p>;
  const error = current.error ?? profiles.query.error;
  if (error) return <ErrorNote error={error} onRetry={() => void refresh()} />;
  const saved = current.data;
  if (!saved || !profiles.query.data)
    return <p className="text-sm text-mute">{t("Checking browser profiles…")}</p>;

  const granted = profiles.query.data.filter((p) => p.kind === "named" && p.agents?.includes(agent));
  const available = (id: string) => id === "shared" || id === "own" || granted.some((p) => p.id === id);
  const unavailable = !saved.available || !available(saved.choice);
  const readOnly = archived || !writable;
  const checking = current.isFetching || profiles.query.isFetching;
  const stale = draft && !save.isPending && draft.expected !== saved.choice;
  const choice = draft?.choice ?? saved.choice;
  const missing = !available(choice) || (choice === saved.choice && unavailable);
  const count = granted.find((p) => p.id === choice)?.agents?.length ?? 0;
  const options = [
    { value: "shared", label: profiles.label(profiles.shared ?? "shared") },
    { value: "own", label: t("Separate profile for this agent") },
    ...granted.map((p) => ({ value: p.id, label: t("Named · {name}", { name: profiles.label(p.id) }) })),
  ];
  const effective = unavailable
    ? t("Profile unavailable")
    : options.find((option) => option.value === saved.choice)?.label;
  const hint = missing
    ? undefined
    : choice === "shared"
      ? t("Agents use these shared sign-ins where their browser and site permissions allow.")
      : choice === "own"
        ? t("This agent’s sign-ins are kept in a separate profile. You can open it too.")
        : tn(count, "1 agent has access to this profile.", "{n} agents have access to this profile.");
  return (
    <div className="flex flex-col gap-3">
      <p className="text-sm text-fg2">
        {t(
          "Used when this agent opens a new tab without choosing a profile. Profile access is managed separately.",
        )}
      </p>
      <p className="text-sm font-medium">
        {t("Saved default")} · {effective}
      </p>
      {!browserTool && (
        <p className="text-sm text-fg2">{t("Opening browser tabs is excluded from this agent’s tools.")}</p>
      )}
      {archived && (
        <p className="text-sm text-fg2">{t("Restore this agent to change its browser profile.")}</p>
      )}
      {!writable && (
        <p className="text-sm text-fg2">
          {t("Update Chausar on the computer hosting this workspace to change the saved profile.")}
        </p>
      )}
      {unavailable && (
        <p role="alert" className="rounded-md bg-wait-soft px-3 py-2 text-sm">
          {t(
            "The saved profile is unavailable. Choose another profile or restore access before opening new tabs with this default.",
          )}
        </p>
      )}
      <Field label={t("Default for new tabs")} hint={hint}>
        <Select
          value={choice}
          disabled={readOnly || save.isPending || checking || !!stale}
          options={
            missing
              ? [
                  { value: choice, label: t("Profile unavailable"), disabled: true },
                  ...options.filter((o) => o.value !== choice),
                ]
              : options
          }
          onChange={(value) => {
            save.reset();
            select(value === saved.choice ? undefined : { choice: value, expected: saved.choice });
          }}
        />
      </Field>
      {draft && !readOnly && (
        <>
          {stale ? (
            <p role="alert" className="text-sm">
              {t("The default changed elsewhere. Check the current choice before editing again.")}
            </p>
          ) : (
            missing && (
              <p role="alert" className="text-sm">
                {t("Access changed. Choose an available profile.")}
              </p>
            )
          )}
          {save.error && !stale && !missing && <ErrorNote error={save.error} />}
          <div className="flex flex-wrap gap-2">
            {!stale && !missing && (
              <Button
                size="sm"
                kind="primary"
                busy={save.isPending}
                disabled={checking}
                onClick={() =>
                  save.mutate(
                    { agent, ...draft },
                    {
                      onSuccess: () => {
                        select(undefined);
                        toast(t("Saved"));
                      },
                      onError: () => void refresh(),
                    },
                  )
                }
              >
                {t("Save profile")}
              </Button>
            )}
            <Button
              size="sm"
              kind="ghost"
              disabled={save.isPending}
              onClick={() => {
                save.reset();
                select(undefined);
              }}
            >
              {stale ? t("Show current choice") : t("Cancel")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
