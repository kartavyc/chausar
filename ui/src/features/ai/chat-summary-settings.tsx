// The default affects the next fresh request in this workspace. Merely opening
// this view must never check a provider or send it a prompt.
import type { ContextPolicy, Timing } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Select } from "@/kit";
import { useMay } from "@/shell/role";

export function ChatSummarySettings({ current }: { current?: ContextPolicy }) {
  const may = useMay("conversations.set_context_policy");
  const supported = useHas("conversations.context_policy");
  const state = useOp(
    "conversations.context_policy",
    {},
    { enabled: supported && may, topics: ["workspaces"] },
  );
  const save = useAction("conversations.set_context_policy");
  if (!supported || (!may && !current)) return null;
  const labels = { earlier: t("Earlier"), standard: t("Standard"), later: t("Later") };
  const timing = (p: ContextPolicy) => (
    <div className="mt-3 grid gap-2">
      <p className="font-medium">{t("Applies to all chats in this workspace.")}</p>
      {may && (
        <Select<Timing>
          label={t("Summary timing for this workspace")}
          value={p.timing}
          disabled={save.isPending || state.isFetching}
          options={(["earlier", "standard", "later"] as const).map((value) => ({
            value,
            label: labels[value],
          }))}
          onChange={(value) => {
            if (value !== p.timing)
              save.mutate(
                { previous: p.timing, timing: value },
                {
                  onSettled: () => {
                    void state.refetch();
                  },
                },
              );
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
  const active = may ? state.data : current;
  return (
    <details className="rounded-xl border border-line p-3 text-sm text-fg2">
      <summary className="cursor-pointer font-medium text-fg">
        {t("Automatic summaries")}
        {active && <span className="ml-2 font-normal text-mute">{labels[active.timing]}</span>}
      </summary>
      {may ? <Load query={state}>{timing}</Load> : current && timing(current)}
    </details>
  );
}
