import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type Provider, asError, useCall, useCurrentServer, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Field, Select } from "@/kit";
import type { CacheMode, PromptCache } from "@/contracts";

export function ProviderPromptCache({ p, business }: { p: Provider; business?: string }) {
  const settings = p.prompt_cache;
  const workspace = useWorkspace();
  const server = useCurrentServer();
  if (!settings) return null;
  return (
    <div className="pb-3 pl-11 text-sm narrow:pl-0">
      {settings.kind === "automatic" ? (
        <p className="text-mute">{t("Prompt caching is managed by the provider.")}</p>
      ) : settings.kind === "unspecified" ? (
        <p className="text-mute">{t("Prompt cache controls are unavailable for this connection.")}</p>
      ) : (
        <CacheChoice
          key={JSON.stringify([server.id, workspace.id, p.id])}
          id={p.id}
          name={p.name}
          account={p.connected && (p.state === "ready" || p.state === "unhealthy") ? p.account : null}
          settings={settings}
          workspace={business ?? workspace.name}
        />
      )}
    </div>
  );
}

function CacheChoice({
  id,
  name,
  account,
  settings,
  workspace,
}: {
  id: string;
  name: string;
  account: Provider["account"];
  settings: PromptCache;
  workspace: string;
}) {
  const supported = useHas("providers.set_prompt_cache");
  const call = useCall();
  const client = useQueryClient();
  const save = useMutation({
    mutationFn: (input: { mode: CacheMode; revision: string }) =>
      call("providers.set_prompt_cache", { id, ...input }).catch((error) => {
        throw asError(error);
      }),
    onSettled: () => client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const { mode, revision } = settings;
  if (!mode) {
    return (
      <p className="text-mute">
        {t("Connect this account and make it available in this workspace to change its prompt cache.")}
      </p>
    );
  }
  const claudeCode = settings.kind === "claude_code";
  const labels: Record<CacheMode, string> = {
    default: claudeCode ? t("Claude Code default") : t("5 minutes (default)"),
    one_hour: t("Request 1 hour"),
    no_request: t("Do not request caching"),
  };
  const options: CacheMode[] = claudeCode ? ["default", "one_hour"] : ["default", "one_hour", "no_request"];
  const hint = claudeCode
    ? [
        account
          ? t("Applies to {account} in all workspaces on this host the next time Claude Code starts.", {
              account,
            })
          : t("Applies to all workspaces on this host the next time Claude Code starts."),
        t("Claude Code decides what to reuse. Keeping prompts for an hour can cost more."),
      ].join(" ")
    : t("Applies to new turns for this account in {workspace}. One-hour cache writes can cost more.", {
        workspace,
      });
  return (
    <div className="flex max-w-lg flex-col gap-1.5">
      {revision && supported ? (
        <Field
          label={t("Prompt cache for {name}", { name })}
          hint={
            <>
              {hint} {t("Changing this choice does not clear anything already cached.")}
            </>
          }
        >
          <Select
            key={claudeCode ? revision : undefined}
            value={mode}
            disabled={save.isPending}
            options={options.map((value) => ({ value, label: labels[value] }))}
            onChange={(next) => {
              if (!save.isPending && next !== mode) save.mutate({ mode: next, revision });
            }}
          />
        </Field>
      ) : (
        <>
          <p>
            {t("Prompt cache for {name}", { name })} · {labels[mode]}
          </p>
          <p className="text-mute">
            {hint} {t("The host owner can change this setting.")}
          </p>
        </>
      )}
      {save.isPending && (
        <p role="status" className="text-mute">
          {t("Saving prompt cache setting…")}
        </p>
      )}
      {save.error && <ErrorNote error={save.error} />}
    </div>
  );
}
