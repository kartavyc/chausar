// Settings only. Opening this view must never check a provider or send it a prompt.
import type { ContextPolicy, SummaryTiming, Timing } from "@/contracts";
import {
  type Provider,
  useAction,
  useCurrentServer,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
  WorkspaceScope,
} from "@/engine";
import { locale, t } from "@/i18n";
import { ErrorNote, Field, Load, Section, Select } from "@/kit";
import { useOwner } from "@/shell/role";

const read = "conversations.context_policy";
const write = "conversations.set_context_policy";

const timingLabels = () => ({ earlier: t("Earlier"), standard: t("Standard"), later: t("Later") });

export function summaryThreshold(p: ContextPolicy) {
  return t(
    "Around {percent}% of the context limit the AI reports, or above about {tokens} tokens of chat history without a saved session.",
    { percent: p.percent, tokens: p.history_tokens.toLocaleString(locale()) },
  );
}

export function ProviderSummarySettings({ p, business }: { p: Provider; business?: string }) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll([read, write]);
  if (!supported || me.error || !me.data?.host_owner) return null;
  return (
    <ProviderSummary
      key={JSON.stringify([server.id, server.url, server.login?.key, workspace.id, p.id])}
      p={p}
      workspace={business ?? workspace.name}
    />
  );
}

function ProviderSummary({ p, workspace }: { p: Provider; workspace: string }) {
  const state = useOp(read, { provider_id: p.id }, { topics: ["providers", "workspaces", "settings"] });
  const save = useAction(write, { quiet: true });
  const current = state.data;
  const provider = current?.provider;
  // Older engines can return the workspace policy for this read. Never
  // render a connection editor unless the engine identified that account.
  if (state.error) return <ErrorNote error={state.error} onRetry={() => void state.refetch()} />;
  if (!current || !provider || provider.id !== p.id) return null;
  const labels = timingLabels();
  const error = save.error;
  const disabled = save.isPending || state.isFetching;
  return (
    <div className="max-w-lg pb-3 pl-11 text-sm narrow:pl-0">
      <Field
        label={t("Summary timing for {name}", { name: p.name })}
        hint={t(
          "Only for this account in {workspace}. Earlier leaves more room for replies. Later keeps more detail. Summaries can use AI credits.",
          { workspace },
        )}
      >
        <Select<Timing | "inherit">
          disabled={disabled}
          value={current.scope === "inherited" ? "inherit" : current.timing}
          options={[
            {
              value: "inherit",
              label: t("Workspace default · {timing}", { timing: labels[provider.workspace_timing] }),
            },
            ...current.choices.map((choice) => ({
              value: choice.timing,
              label: labels[choice.timing],
              hint: t("{percent}% full or about {tokens} tokens without a saved session", {
                percent: choice.percent,
                tokens: choice.history_tokens.toLocaleString(locale()),
              }),
            })),
          ]}
          onChange={(value) => {
            if (disabled) return;
            save.mutate(
              {
                provider,
                previous: current.timing,
                timing: value === "inherit" ? provider.workspace_timing : value,
                expected_scope: current.scope,
                inherit: value === "inherit",
              },
              { onSettled: () => void state.refetch() },
            );
          }}
        />
      </Field>
      {current.scope === "provider" && <p className="mt-1 nums text-mute">{summaryThreshold(current)}</p>}
      {error && (
        <ErrorNote
          error={error}
          onRetry={() => {
            save.reset();
            void state.refetch();
          }}
        />
      )}
    </div>
  );
}

export function ServerSummarySettings() {
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll([read, write]);
  if (!supported || !online || me.error || !me.data?.host_owner) return null;
  return (
    <WorkspaceScope workspace={null}>
      <SummarySettings server />
    </WorkspaceScope>
  );
}

export function ChatSummarySettings({ current }: { current?: ContextPolicy }) {
  const owner = useOwner();
  const supported = useHasAll([read, write]);
  if (!supported || (!owner && !current)) return null;
  return <SummarySettings server={false} current={current} readOnly={!owner} />;
}

function SummarySettings({
  server,
  current,
  readOnly,
}: {
  server: boolean;
  current?: ContextPolicy;
  readOnly?: boolean;
}) {
  const state = useOp(read, {}, { enabled: !readOnly, topics: ["workspaces", "settings"] });
  const save = useAction(write, { quiet: true });
  const labels = timingLabels();
  const timing = (p: ContextPolicy | SummaryTiming) => {
    const scope = "scope" in p ? p.scope : undefined;
    const defaultTiming = "server_timing" in p ? p.server_timing : undefined;
    const canInherit = !server && !!defaultTiming && !!scope;
    const disabled = save.isPending || state.isFetching || !!save.error;
    return (
      <div className="mt-3 grid gap-2 text-sm text-fg2">
        <p className="font-medium">
          {server
            ? t("Applies to workspaces on this server unless they have their own timing.")
            : t("Applies unless you choose a different timing for an account in AI settings.")}
        </p>
        {!readOnly && (
          <Field
            label={server ? t("Summary timing for this server") : t("Summary timing for this workspace")}
          >
            <Select<Timing | "inherit">
              value={canInherit && scope === "inherited" ? "inherit" : p.timing}
              disabled={disabled}
              options={[
                ...(canInherit
                  ? [
                      {
                        value: "inherit" as const,
                        label: t("Server default · {timing}", { timing: labels[defaultTiming] }),
                      },
                    ]
                  : []),
                ...(["earlier", "standard", "later"] as const).map((value) => ({
                  value,
                  label: labels[value],
                })),
              ]}
              onChange={(value) => {
                const next = value === "inherit" ? defaultTiming : value;
                if (disabled || !next) return;
                save.mutate(
                  {
                    previous: p.timing,
                    timing: next,
                    ...(scope && {
                      expected_scope: scope,
                      expected_server: defaultTiming,
                      inherit: value === "inherit",
                    }),
                  },
                  { onSettled: () => void state.refetch() },
                );
              }}
            />
          </Field>
        )}
        {save.error && (
          <ErrorNote
            error={save.error}
            onRetry={() => {
              save.reset();
              void state.refetch();
            }}
          />
        )}
        <p className="nums">{summaryThreshold(p)}</p>
        <p className="text-mute">
          {t(
            "Earlier saves room for replies. Later keeps more detail. Providers may shorten chats on their own. Making a summary can use AI credits.",
          )}
        </p>
      </div>
    );
  };
  if (server) {
    if (state.data && state.data.scope !== "server") return null;
    return (
      <Section title={t("Automatic summaries")}>
        <Load query={state}>{timing}</Load>
      </Section>
    );
  }
  const active = readOnly ? current : state.data;
  return (
    <details className="rounded-xl border border-line p-3 text-sm text-fg2">
      <summary className="cursor-pointer font-medium text-fg">
        {t("Automatic summaries")}
        {active && <span className="ml-2 font-normal text-mute">{labels[active.timing]}</span>}
      </summary>
      {readOnly ? current && timing(current) : <Load query={state}>{timing}</Load>}
    </details>
  );
}
