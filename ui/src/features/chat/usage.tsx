import { FoldVertical } from "lucide-react";
import type { ReactNode } from "react";
import type { ContextUse } from "@/contracts";
import { type Conversation, useAction, useHas, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { ChatSummarySettings } from "@/features/ai/chat-summary-settings";
import { Plan } from "@/features/ai/provider-row";
import { said } from "@/i18n/said";
import { locale, t } from "@/i18n";
import { Button, Dialog, Load } from "@/kit";
import { useConversationAccess, useMay, useOwner } from "@/shell/role";

export function ContextReading({ row }: { row: ContextUse }) {
  const format = (tokens: number) => tokens.toLocaleString(locale());
  const used = format(row.used_tokens);
  const limit = row.window_tokens ? format(row.window_tokens) : undefined;
  return (
    <div className="nums text-sm text-fg2">
      {!row.reported
        ? limit
          ? t("About {n} tokens of recent messages. The model limit is {limit} tokens.", { n: used, limit })
          : t("About {n} tokens of recent messages. The AI did not report a context size.", { n: used })
        : limit
          ? t("{n} of {limit} tokens in context", { n: used, limit })
          : t("{n} tokens in context. Limit unknown.", { n: used })}
      {row.summary_limit && <p className="mt-1 text-xs text-mute">{said(row.summary_limit)}</p>}
      {(row.input_tokens || row.output_tokens) && (
        <div className="mt-1 flex flex-wrap gap-x-3 text-xs text-mute">
          <span>{t("Last reply")}</span>
          {row.input_tokens && <span>{t("{n} read", { n: format(row.input_tokens) })}</span>}
          {row.cached_tokens && (
            <span>{t("{n} of those reused from cache", { n: format(row.cached_tokens) })}</span>
          )}
          {row.output_tokens && <span>{t("{n} written", { n: format(row.output_tokens) })}</span>}
        </div>
      )}
    </div>
  );
}

export function ChatUsage({
  chat,
  close,
  actions,
}: {
  chat: Conversation;
  close: () => void;
  actions?: ReactNode;
}) {
  const id = chat.id;
  const { byId } = useAgents();
  const owner = useOwner();
  const mayList = useMay("providers.list");
  const allowed = owner && mayList;
  const providers = useOp("providers.list", {}, { enabled: !!allowed, topics: ["providers"] });
  const mayRequest = useMay("conversations.compact");
  const compactNow = "conversations.compact_now";
  const hasCompactNow = useHas(compactNow);
  const mayCompactNow = useMay(compactNow);
  const access = useConversationAccess(chat);
  const q = useOp(
    "conversations.context",
    { id },
    { topics: ["agents", "conversations", "messages", "providers", "runs", "workspaces"] },
  );
  const ask = useAction("conversations.compact");
  const shorten = useAction(compactNow, { onSuccess: () => void q.refetch() });
  return (
    <Dialog
      open
      title={t("Chat history and AI usage")}
      about={chat.title || undefined}
      actions={actions}
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <Load query={q}>
        {(data) => {
          const plans = allowed
            ? providers.data?.filter(
                (p) =>
                  p.limits.length > 0 &&
                  p.works_here !== false &&
                  data.agents.some((row) => row.provider_id === p.id),
              )
            : [];
          return (
            <div className="grid gap-3 text-sm">
              <p className="text-fg2">
                {t(
                  "Your chat stays intact. Agents can use a summary of older messages to make room for replies.",
                )}
              </p>
              {data.agents.map((row) => {
                const person = byId.get(row.agent_id);
                const account =
                  allowed && providers.data?.find((p) => p.id === row.provider_id && p.works_here !== false);
                return (
                  <div key={row.agent_id} className="grid gap-2 rounded-xl border border-line p-3">
                    <div className="flex items-center gap-2">
                      <Face agent={person} size={28} />
                      <div className="min-w-0 grow">
                        <div className="truncate font-medium">{agentName(person)}</div>
                        {account && <div className="truncate text-xs text-mute">{account.name}</div>}
                      </div>
                      {row.percent != null && (
                        <span className="nums font-medium">{t("{n}% full", { n: row.percent })}</span>
                      )}
                    </div>
                    {row.percent != null && (
                      <div aria-hidden className="relative h-1.5 rounded-full bg-line">
                        <div className="h-full rounded-full bg-accent" style={{ width: row.percent + "%" }} />
                        {data.policy && (
                          <span
                            className="absolute -top-0.5 h-2.5 w-0.5 bg-fg"
                            style={{ left: data.policy.percent + "%" }}
                          />
                        )}
                      </div>
                    )}
                    <ContextReading row={row} />
                    {row.compact_next && (
                      <p className="text-fg2">{t("Waiting for chat history to be shortened.")}</p>
                    )}
                    {!row.summary_limit &&
                      !row.compact_next &&
                      row.percent != null &&
                      data.policy &&
                      row.percent >= data.policy.percent && (
                        <p className="text-fg2">{t("At the automatic summary threshold.")}</p>
                      )}
                  </div>
                );
              })}
              {plans?.map((p) => (
                <details key={p.id} className="rounded-xl border border-line p-3">
                  <summary className="cursor-pointer font-medium">
                    {t("Account limits for {name}", { name: p.name })}
                  </summary>
                  <div className="mt-3">
                    <Plan p={p} readOnly />
                  </div>
                </details>
              ))}
              {data.summary && (
                <details className="rounded-xl border border-line p-3">
                  <summary className="cursor-pointer font-medium">
                    {t("AI summary of earlier messages")}
                  </summary>
                  <p className="mt-3 whitespace-pre-wrap text-fg2 [overflow-wrap:anywhere]">{data.summary}</p>
                </details>
              )}
              {data.policy && <ChatSummarySettings current={data.policy} />}
              {hasCompactNow &&
                mayCompactNow &&
                access("chat") &&
                (data.can_compact_now || shorten.isPending) && (
                  <div className="grid gap-2">
                    <p className="text-xs text-mute">
                      {t("Summarize earlier messages now. This can use AI credits.")}
                    </p>
                    <Button
                      icon={FoldVertical}
                      busy={shorten.isPending}
                      disabled={ask.isPending}
                      onClick={() => shorten.mutate({ id })}
                    >
                      {t("Compact now")}
                    </Button>
                  </div>
                )}
              {shorten.isSuccess && (
                <p role="status" className="text-sm text-fg2">
                  {t("History shortened. Your messages stay here.")}
                </p>
              )}
              {mayRequest && access("chat") && data.can_compact && (
                <div className="grid gap-2">
                  <p className="text-xs text-mute">
                    {t(
                      "Request a shorter history before each connection replies again. This can use AI credits. Work in progress continues.",
                    )}
                  </p>
                  <Button
                    icon={FoldVertical}
                    busy={ask.isPending || (ask.isSuccess && q.isFetching)}
                    disabled={shorten.isPending}
                    onClick={() =>
                      ask.mutate(
                        { id },
                        {
                          onSuccess: () => {
                            void q.refetch();
                          },
                        },
                      )
                    }
                  >
                    {t("Shorten history before the next reply")}
                  </Button>
                </div>
              )}
              {ask.data && (!ask.data.queued || data.agents.some((row) => row.compact_next)) && (
                <p role="status" className="text-sm text-fg2">
                  {ask.data.queued
                    ? t("Request queued. Your messages stay here.")
                    : data.agents.some((row) => row.summary_limit)
                      ? said(ask.data.note)
                      : t("There is no more history to shorten.")}
                </p>
              )}
            </div>
          );
        }}
      </Load>
    </Dialog>
  );
}
