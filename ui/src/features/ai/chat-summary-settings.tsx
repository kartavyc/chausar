// Settings only. Opening this view must never check a provider or send it a prompt.
import type { ContextPolicy, SummaryTiming, Timing } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, WorkspaceScope } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Field, Load, Section, Select } from "@/kit";
import { useOwner } from "@/shell/role";

const read = "conversations.context_policy";
const write = "conversations.set_context_policy";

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
  const labels = { earlier: t("Earlier"), standard: t("Standard"), later: t("Later") };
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
            : t("Applies to all chats in this workspace.")}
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
        <p className="nums">
          {t(
            "Around {percent}% of the context limit the AI reports, or above about {tokens} tokens of chat history without a saved session.",
            { percent: p.percent, tokens: p.history_tokens.toLocaleString() },
          )}
        </p>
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
