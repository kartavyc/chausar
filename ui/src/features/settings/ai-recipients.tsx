import type { UseQueryResult } from "@tanstack/react-query";
import type { ReactNode } from "react";
import type { Agent, Choices, Conversation, ReviewStatus, RoutineRow } from "@/contracts";
import { type EngineError, type Provider, useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { BackupSummary } from "@/features/ai/backups";
import { useProviders } from "@/features/ai/use-providers";
import { TOPICS as ROUTINE_TOPICS } from "@/features/routines/words";
import { t } from "@/i18n";
import { ErrorNote, List, Load, Section } from "@/kit";
import { Link } from "@/shell/router";
import { useOwner } from "@/shell/role";
import { Recipient, resolved } from "./ai-recipient";
import type { MemoryAiStatus } from "./memory-review-ai";
import { settingPath } from "./targets";

/** The most the chat list gives in one read. */
const CHATS = 1000;

/**
 * Every saved choice that decides which account receives work, in one place. It only reads: nothing
 * here checks an account, asks a model or changes a choice. Changes stay on the screens that own them.
 */
export function AiRecipients() {
  const owner = useOwner();
  const workspace = useWorkspace();
  const { has, query } = useProviders();
  if (!owner || !has) return null;
  return (
    <div className="text-sm">
      <p className="mb-6 text-fg2">
        {t(
          "Which accounts can receive each kind of work in {workspace}. Opening this page sends no messages to any model.",
          { workspace: workspace.name },
        )}
      </p>
      <Fresh query={query}>{(list) => <Kinds list={list} />}</Fresh>
    </div>
  );
}

/** Old answers stay readable after a failed refresh, but never pass for current ones. */
function Fresh<T>({
  query,
  children,
}: {
  query: UseQueryResult<T, EngineError>;
  children: (v: T) => ReactNode;
}) {
  return (
    <>
      {query.data !== undefined && query.error && (
        <>
          <p className="font-medium">{t("This could not be refreshed and may be out of date.")}</p>
          <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
        </>
      )}
      <Load query={query}>{children}</Load>
    </>
  );
}

function Change({ to, children }: { to: string; children: ReactNode }) {
  return (
    <p className="mt-2">
      <Link className="text-accent-text underline" to={to}>
        {children}
      </Link>
    </p>
  );
}

function Kinds({ list }: { list: Provider[] }) {
  const choicesRead = useHas("providers.choices");
  const ruleRead = useHas("agents.required_ai");
  const agentsRead = useHas("agents.list");
  const chatsRead = useHas("conversations.list");
  const routinesRead = useHas("routines.list");
  const reviewsRead = useHas("agents.background_reviews");
  const approvalRead = useHasAll(["settings.get", "providers.list"]);
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const rule = useOp("agents.required_ai", {}, { topics: ["agents", "workspaces"] });

  // Whose choice counts depends on the rule for every agent, so nothing is listed before it is known.
  const own = (usual: Choices) => (
    <>
      <Shared list={list} choices={usual} />
      {agentsRead && <Agents list={list} choices={usual} />}
      {chatsRead && <Chats list={list} choices={usual} />}
      {routinesRead && <CheckIns list={list} />}
    </>
  );

  return (
    <>
      {choicesRead && (
        <Fresh query={choices}>
          {(usual) => {
            const work = ruleRead ? (
              <Fresh query={rule}>
                {(required) =>
                  required.choice ? (
                    <Section title={t("One AI for every agent")}>
                      <Recipient list={list} choice={resolved(required.choice, list, usual)} />
                      <p className="mt-1 text-fg2">
                        {t(
                          "Agents, chats and check-ins all use this account. Their own choices are kept but not used, and no backup takes over.",
                        )}
                      </p>
                      <Change to="/agents">{t("Change on the Agents page")}</Change>
                    </Section>
                  ) : (
                    own(usual)
                  )
                }
              </Fresh>
            ) : (
              own(usual)
            );
            return (
              <>
                <Section title={t("The usual AI")}>
                  <Recipient list={list} choice={resolved({}, list, usual)} />
                  <p className="mt-1 text-fg2">{t("Work with no choice of its own uses this.")}</p>
                  <Change to={settingPath("default-ai")}>{t("Change the usual AI and backups")}</Change>
                </Section>
                {work}
              </>
            );
          }}
        </Fresh>
      )}
      {approvalRead && <ApprovalReview list={list} />}
      {reviewsRead && <BackgroundReviews list={list} />}
      <p className="text-fg2">
        {t(
          "Not listed here: voice, picture and video services, memory services you share a chat with, workflow steps that name their own AI, and an AI you pick for a single request. Check those where you use them.",
        )}
      </p>
    </>
  );
}

function Shared({ list, choices }: { list: Provider[]; choices: Choices }) {
  return (
    <Section title={t("Shared backups")}>
      {choices.fallback.length ? (
        <>
          <p className="mb-1 text-fg2">
            {t(
              "If the first AI cannot answer in a chat or task, these are tried in order after any backups the agent has. They can receive that conversation.",
            )}
          </p>
          <BackupSummary list={list} choices={choices.fallback} />
        </>
      ) : (
        <p>{t("No shared backups. Agents may have their own list.")}</p>
      )}
    </Section>
  );
}

function Agents({ list, choices }: { list: Provider[]; choices: Choices }) {
  const workspace = useWorkspace();
  const query = useOp("agents.list", {}, { topics: ["agents"] });
  return (
    <Section title={t("Agents")}>
      <p className="text-fg2">
        {t("Chats, tasks, summaries and suggestions use the agent’s AI unless the chat has its own.")}
      </p>
      <Fresh query={query}>
        {(all) => {
          const team = all.filter((a) => a.workspace_id === workspace.id && a.state !== "archived");
          if (!team.length) return <p className="mt-2">{t("No agents here yet.")}</p>;
          return (
            <List>
              {team.map((a) => (
                <AgentRow key={a.id} a={a} list={list} choices={choices} />
              ))}
            </List>
          );
        }}
      </Fresh>
    </Section>
  );
}

function AgentRow({ a, list, choices }: { a: Agent; list: Provider[]; choices: Choices }) {
  const chosen = Boolean(a.provider_id || a.model);
  const backups = a.fallbacks ?? [];
  return (
    <li className="grid gap-1 py-3">
      <Link className="font-medium wrap-anywhere underline" to={`/agents/${a.id}`}>
        {agentName(a)}
      </Link>
      <p className="text-fg2">{chosen ? t("Has its own choice") : t("Uses the usual AI")}</p>
      <Recipient list={list} choice={resolved(a, list, choices)} />
      {a.wait_for_ai ? (
        <p className="text-fg2">{t("Never switches accounts automatically.")}</p>
      ) : backups.length ? (
        <>
          <p className="text-fg2">{t("Its backups, tried before the shared ones:")}</p>
          <BackupSummary list={list} choices={backups} />
        </>
      ) : (
        <p className="text-fg2">
          {choices.fallback.length ? t("Only the shared backups.") : t("No backups.")}
        </p>
      )}
      {a.fallback_ai && (
        <>
          <p className="text-fg2">{t("On a backup for now, because the first account is out of quota:")}</p>
          <Recipient list={list} choice={resolved(a.fallback_ai, list, choices)} />
        </>
      )}
      {a.next_ai && (
        <>
          <p className="text-fg2">{t("Changes after current work to:")}</p>
          <Recipient list={list} choice={resolved(a.next_ai, list, choices)} />
        </>
      )}
    </li>
  );
}

const ownAi = (c: Conversation) => Boolean(c.choice || c.ai_backups || c.next_ai);

function Chats({ list, choices }: { list: Provider[]; choices: Choices }) {
  const query = useOp(
    "conversations.list",
    { include_work: true, limit: CHATS },
    { topics: ["conversations"] },
  );
  return (
    <Section title={t("Chats with their own AI")}>
      <Fresh query={query}>
        {(all) => {
          const own = all.filter(ownAi);
          return (
            <>
              {own.length ? (
                <List>
                  {own.map((c) => (
                    <ChatRow key={c.id} chat={c} list={list} choices={choices} />
                  ))}
                </List>
              ) : (
                <p>{t("No chats have their own AI.")}</p>
              )}
              <p className="mt-1 text-mute">
                {all.length >= CHATS
                  ? t("Only the {n} most recent chats are checked. Archived chats are not listed.", {
                      n: CHATS,
                    })
                  : t("Archived chats are not listed.")}
              </p>
            </>
          );
        }}
      </Fresh>
    </Section>
  );
}

function ChatRow({ chat, list, choices }: { chat: Conversation; list: Provider[]; choices: Choices }) {
  const next = chat.next_ai;
  return (
    <li className="grid gap-1 py-3">
      <Link className="font-medium wrap-anywhere underline" to={`/chat/${chat.id}`}>
        {cleanText(chat.title) || t("Chat without a name")}
      </Link>
      {chat.choice ? (
        <Recipient list={list} choice={resolved(chat.choice, list, choices)} />
      ) : (
        <p className="text-fg2">{t("Uses its agents’ AI.")}</p>
      )}
      {chat.ai_backups &&
        (chat.ai_backups.length ? (
          <>
            <p className="text-fg2">{t("Backups for this chat only:")}</p>
            <BackupSummary list={list} choices={chat.ai_backups} />
          </>
        ) : (
          <p className="text-fg2">{t("No backups for this chat.")}</p>
        ))}
      {next &&
        (next.choice ? (
          <>
            <p className="text-fg2">{t("Changes after current work to:")}</p>
            <Recipient list={list} choice={resolved(next.choice, list, choices)} />
          </>
        ) : (
          <p className="text-fg2">{t("Goes back to its agents’ AI after current work.")}</p>
        ))}
    </li>
  );
}

const checkInChoice = (r: RoutineRow) => ("prompt" in r.do ? r.do.choice : null);
const upcoming = (r: RoutineRow) => r.state !== "finished" && r.state !== "removed";

function CheckIns({ list }: { list: Provider[] }) {
  const query = useOp("routines.list", {}, { topics: ROUTINE_TOPICS });
  return (
    <Section title={t("Check-ins with their own AI")}>
      <Fresh query={query}>
        {(all) => {
          const own = all.filter((r) => upcoming(r) && checkInChoice(r));
          return own.length ? (
            <>
              <p className="text-fg2">
                {t(
                  "A check-in listed here does not switch to another account. Other check-ins follow their agent’s AI.",
                )}
              </p>
              <List>
                {own.map((r) => (
                  <li className="grid gap-1 py-3" key={r.id}>
                    <Link className="font-medium wrap-anywhere underline" to={`/routines?open=${r.id}`}>
                      {cleanText(r.title)}
                    </Link>
                    {r.state === "paused" && <p className="text-fg2">{t("Paused")}</p>}
                    <Recipient list={list} choice={checkInChoice(r)!} />
                  </li>
                ))}
              </List>
            </>
          ) : (
            <p>{t("No check-in has its own AI. They follow their agent’s AI.")}</p>
          );
        }}
      </Fresh>
    </Section>
  );
}

type Reviewer = { provider_id: string; model: string };

/** A saved value this screen cannot read is reported, never shown as switched off. */
function reviewers(value: unknown): Reviewer[] | null {
  const saved = (value as { reviewers?: unknown } | null)?.reviewers;
  return Array.isArray(saved) &&
    saved.length > 0 &&
    saved.every((r) => typeof r?.provider_id === "string" && typeof r?.model === "string")
    ? (saved as Reviewer[])
    : null;
}

function ApprovalReview({ list }: { list: Provider[] }) {
  const query = useOp("settings.get", { key: "permissions.automatic_review" }, { topics: ["settings"] });
  return (
    <Section title={t("Automatic approval review")}>
      <Fresh query={query}>
        {(value) => {
          if (value === null) return <p>{t("Automatic approval review is off.")}</p>;
          const saved = reviewers(value);
          if (!saved) return <p role="alert">{t("Review settings need attention.")}</p>;
          return (
            <>
              <p className="mb-1 text-fg2">
                {t(
                  "Before file changes, these models see the kind of change and basic safety flags, in every workspace on this server. They are tried in order.",
                )}
              </p>
              <ol className="ml-5 list-decimal">
                {saved.map((r) => (
                  <li key={JSON.stringify([r.provider_id, r.model])} className="py-0.5">
                    <Recipient list={list} choice={r} />
                  </li>
                ))}
              </ol>
            </>
          );
        }}
      </Fresh>
      <Change to={settingPath("approval-review")}>{t("Change approval review")}</Change>
    </Section>
  );
}

const reviewTopics = ["background_reviews", "providers", "agents", "workspaces"];

// An older server has no separate memory review AI.
type Reviews = Omit<ReviewStatus, "memory_ai"> & { memory_ai?: ReviewStatus["memory_ai"] };

function BackgroundReviews({ list }: { list: Provider[] }) {
  const query = useOp("agents.background_reviews", {}, { topics: reviewTopics, every: 30_000 });
  return (
    <Section title={t("Background reviews")}>
      <Fresh query={query}>{(saved) => <Reviewing list={list} saved={saved} />}</Fresh>
      <Change to={settingPath("experiments")}>{t("Change background reviews")}</Change>
    </Section>
  );
}

function Reviewing({ list, saved }: { list: Provider[]; saved: Reviews }) {
  const agents = useOp("agents.list", {}, { topics: ["agents"] });
  if (!saved.agent_id) return <p>{t("Background reviews are off.")}</p>;
  const agent = agents.data?.find((a) => a.id === saved.agent_id);
  const used = saved.selection;
  // The review status names the account. Show its sign-in only when that name means one account.
  const named = list.filter((p) => p.name === used?.provider);
  const account = named.length === 1 ? named[0]!.account : null;
  const memory: MemoryAiStatus | undefined = saved.memory_ai;
  return (
    <div className="grid gap-1">
      {saved.needs_consent && (
        <p role="status">{t("Reviews are paused. Nothing is sent for review until you agree again.")}</p>
      )}
      <p className="text-fg2">
        {agent ? t("Review agent: {name}", { name: agentName(agent) }) : t("Review agent unavailable")}
      </p>
      <p className="text-fg2">
        {saved.needs_consent
          ? t("If you agree again, idle chats and finished replies would go to:")
          : t("Idle chats and finished replies go to:")}
      </p>
      {used ? (
        <p className="wrap-anywhere">{[used.provider, used.model, account].filter(Boolean).join(" · ")}</p>
      ) : (
        <p>{t("The review agent’s AI cannot be used for reviews now.")}</p>
      )}
      {memory && (
        <>
          <p className="mt-2 font-medium">{t("Memory reviews")}</p>
          {memory.needs_consent && !saved.needs_consent && (
            <p role="status">
              {t("Memory reviews are paused. Check their account and model, then agree again.")}
            </p>
          )}
          {memory.lower_cost ? (
            memory.needs_consent || !memory.selection ? null : (
              <Recipient list={list} choice={{ ...memory.choice, model: memory.selection.model }} />
            )
          ) : memory.choice ? (
            <Recipient list={list} choice={memory.choice} />
          ) : (
            <p>{t("Same account as the review agent.")}</p>
          )}
        </>
      )}
    </div>
  );
}
