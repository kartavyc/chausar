import { lazy, Suspense, useState } from "react";
import type { Agent, Conversation, Provider } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { ownerConnects } from "@/features/ai/where";
import { t } from "@/i18n";
import { Button, Dialog, List, Waiting } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { DraftModel } from "./draft-model";
import { ChatModel } from "./chat-model";
import { FinishReply, type InterruptedReply } from "./finish-reply";
import type { Issue } from "./provider-status";

const Account = lazy(async () => ({ default: (await import("@/features/ai/provider-row")).ProviderRow }));

type Chat = { conversation: Conversation; team: Agent[] };
type Props = { id?: string; issue: Issue; chat?: Chat; reply?: InterruptedReply };

function NextAI({ conversation, team }: Chat) {
  const schedule = useHas("conversations.schedule_ai");
  const choose = useHas("conversations.choose_ai");
  if (
    !choose ||
    !schedule ||
    conversation.kind === "work" ||
    !team.length ||
    team.length !== conversation.agent_ids.length ||
    team.some((a) => a.required_ai)
  )
    return null;
  // Reuse the chat editor. It explains the queue boundary and checks the
  // previous choice again before accepting an explicit scheduled change.
  return (
    <DraftModel
      value={{
        render: ({ review }) => (
          <Button size="sm" aria-haspopup="dialog" onClick={() => review()}>
            {t("Use another AI")}
          </Button>
        ),
      }}
    >
      <ChatModel conversation={conversation} team={team} />
    </DraftModel>
  );
}

// A credit error in the transcript only has the chat ID. Read its current
// work before offering a scheduled change, just as the live waiting line does.
function BusyChat({ reply }: { reply: InterruptedReply }) {
  const id = reply.chat;
  const { byId } = useWho();
  const query = useOp("conversations.get", { id }, { topics: ["conversations", "runs", "queued_messages"] });
  const chat = query.data;
  if (query.error || chat?.id !== id || chat.kind !== "direct") return null;
  if (!chat.queued && !chat.active.some((run) => run.id !== reply.id)) return null;
  return <NextAI conversation={chat} team={chat.agent_ids.flatMap((agent) => byId.get(agent) ?? [])} />;
}

function identity(p: Provider, plan: boolean) {
  // Credit depletion can change readiness while this dialog is opening.
  // Disconnecting still uses the full impact review in the account controls.
  const account = plan && p.continuity?.account_revision;
  return JSON.stringify([
    p.id,
    p.name,
    p.kind,
    p.custom,
    p.connected,
    p.account,
    p.base_url,
    p.works_here,
    account || p.continuity?.revision,
    account ? null : p.work_revision,
    account ? null : p.state,
    p.version,
  ]);
}

export function ProviderRecovery({ id, issue, chat, reply }: Props) {
  const owner = useOwner();
  const list = useMay("providers.list");
  const connect = useMay("providers.connect");
  const supported = useHas("providers.list");
  const hasConnect = useHas("providers.connect");
  if (owner == null || issue === "offline" || issue === "retry") return null;
  if (owner && (!list || !connect || !supported || !hasConnect)) return null;
  if (!owner) {
    if (issue === "service") return null;
    return (
      <span className="text-fg2">
        {issue === "access"
          ? ownerConnects()
          : issue === "credit" || issue === "limit"
            ? t("Ask the owner to check the AI plan.")
            : issue === "update"
              ? t("Ask the owner to update the AI program.")
              : t("Ask the owner to restore access to the AI this chat uses.")}
      </span>
    );
  }
  if (issue === "service" && chat) return <NextAI {...chat} />;
  return <Review key={JSON.stringify([id, issue, reply])} id={id} issue={issue} chat={chat} reply={reply} />;
}

function Review({ id, issue, chat, reply }: Props) {
  const query = useOp("providers.list", {}, { enabled: !!id, topics: ["providers", "usage"] });
  const [seen, review] = useState<{ account: string; checking: boolean }>();
  const matches = id && id !== "default" && !query.error ? query.data?.filter((p) => p.id === id) : [];
  const plan = issue === "limit" || issue === "credit";
  const matched = matches?.length === 1 ? matches[0] : undefined;
  const account = plan && (!matched?.connected || matched.works_here === false) ? undefined : matched;
  const label = plan ? t("Review AI plan") : issue === "update" ? t("Check AI setup") : t("AI settings");
  const settings = (
    <Button size="sm" asChild>
      <Link to="/settings/ai?show=ai-accounts">{t("AI settings")}</Link>
    </Button>
  );
  if (!seen && !account) return settings;
  return (
    <>
      <Button
        size="sm"
        aria-haspopup="dialog"
        onClick={() => {
          if (!account) return;
          // Check once at opening. Background refreshes must not unmount
          // a sign-in form while the owner types.
          const check = { account: identity(account, plan), checking: true };
          review(check);
          void query.refetch().then(() => {
            review((current) => (current === check ? { ...check, checking: false } : current));
          });
        }}
      >
        {label}
      </Button>
      {seen && (
        <Dialog
          open
          title={label}
          onOpenChange={(open) => {
            if (!open) review(undefined);
          }}
        >
          {seen.checking ? (
            <Waiting />
          ) : !account || seen.account !== identity(account, plan) ? (
            <p role="status">{t("This connection changed. Close this window and open the account again.")}</p>
          ) : (
            <div className="grid gap-3 text-sm">
              {plan && (
                <p>
                  {t(
                    "Check the account, plan and charges with your AI provider. Opening this page makes no purchase.",
                  )}
                </p>
              )}
              {account.connected && <p>{t("Testing the AI sends a short message and may cost money.")}</p>}
              <Suspense fallback={<Waiting />}>
                <List>
                  <Account p={account} />
                </List>
              </Suspense>
              {reply && plan ? (
                <FinishReply
                  fallback={chat ? <NextAI {...chat} /> : <BusyChat reply={reply} />}
                  reply={reply}
                  from={account.id}
                  list={query.data ?? []}
                  close={() => review(undefined)}
                />
              ) : (
                chat && plan && <NextAI {...chat} />
              )}
            </div>
          )}
        </Dialog>
      )}
    </>
  );
}
