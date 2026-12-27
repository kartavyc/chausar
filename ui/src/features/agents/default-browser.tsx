import { useState } from "react";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, Section, Select, toast } from "@/kit";
import { Link } from "@/shell/router";
import { useTabProfiles } from "@/features/browser/profile-label";

/** Owner only. The choice affects a new tab without an explicit profile, never a grant. */
export function DefaultBrowser({ agent }: { agent: string }) {
  const supported = useHasAll(["browser.profile_default", "browser.profile_default_set", "browser.profiles"]);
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
      <ProfileChoice key={workspace.id + "/" + agent} agent={agent} />
    </Section>
  );
}

function ProfileChoice({ agent }: { agent: string }) {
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
  const stale = draft && !save.isPending && draft.expected !== saved.choice;
  const choice = draft?.choice ?? saved.choice;
  const missing = !available(choice) || (choice === saved.choice && unavailable);
  const count = granted.find((p) => p.id === choice)?.agents?.length ?? 0;
  const options = [
    { value: "shared", label: profiles.label(profiles.shared ?? "shared") },
    { value: "own", label: t("Separate profile for this agent") },
    ...granted.map((p) => ({ value: p.id, label: t("Named · {name}", { name: profiles.label(p.id) }) })),
  ];
  const hint = missing
    ? undefined
    : choice === "shared"
      ? t("All agents with browser access can use these sign-ins.")
      : choice === "own"
        ? t("Other agents cannot use these sign-ins. You can still open this profile.")
        : tn(count, "1 agent has access to this profile.", "{n} agents have access to this profile.");
  return (
    <div className="flex flex-col gap-3">
      <p className="text-sm text-fg2">
        {t("Used for new tabs in Chausar unless another profile is chosen. This grants no extra access.")}
      </p>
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
          disabled={save.isPending || !!stale}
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
      {draft && (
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
