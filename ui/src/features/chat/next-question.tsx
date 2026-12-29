import { useQuery } from "@tanstack/react-query";
import { Lightbulb, X } from "lucide-react";
import { type RefObject, useEffect, useState } from "react";
import type { ChatSuggestion, Conversation, Message, ReviewStatus } from "@/contracts";
import {
  asError,
  opQuery,
  useAction,
  useCall,
  useEngine,
  useHas,
  useHasAll,
  useOp,
  useWorkspace,
} from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { backgroundReviewOps } from "@/features/settings/experiments";
import { goToSetting } from "@/features/settings/target";
import { t } from "@/i18n";
import { Button, Checkbox, IconButton, Spinner, store, useStore } from "@/kit";
import { useOwner } from "@/shell/role";
import type { DraftStore } from "./drafts";
import { isReviewSuggestion } from "./parts";

// A previous local opt-in never authorises paid work with the app closed.
// Remember dismissals on this device, never the words of an offer.
type Preference = { enabled?: boolean; last?: string };
const preferences = store<Record<string, Preference>>("chausar.next-question", {});

type Props = {
  chat: Conversation;
  messages: Message[];
  source: DraftStore;
  identity: string;
  input: RefObject<HTMLTextAreaElement | null>;
};

export function NextQuestion(props: Props) {
  const { chat, messages, identity } = props;
  const owner = useOwner();
  const available = useHas("conversations.suggest");
  const last = messages.at(-1);
  const posted =
    !!last && last.sender.kind === "agent" && !last.run_id && last.parts.some(isReviewSuggestion);
  const reply = messages.at(posted ? -2 : -1);
  const question = messages.at(posted ? -3 : -2);
  if (
    !owner ||
    !available ||
    chat.kind !== "direct" ||
    chat.origin === "history_import" ||
    chat.state !== "open" ||
    chat.active.length ||
    chat.queued ||
    chat.agent_ids.length !== 1 ||
    !reply ||
    !question ||
    reply.sender.kind !== "agent" ||
    reply.sender.agent_id !== chat.agent_ids[0] ||
    question.sender.kind !== "owner" ||
    !reply.run_id ||
    !reply.provenance?.provider ||
    reply.edited_at ||
    question.edited_at ||
    question.reply_to ||
    question.state !== "complete" ||
    reply.state !== "complete" ||
    question.parts.length !== 1 ||
    question.parts[0]?.type !== "text" ||
    !reply.parts.some((p) => p.type === "text")
  )
    return null;
  const key = JSON.stringify([
    identity,
    chat.choice,
    chat.agent_ids,
    reply.id,
    question.id,
    reply.updated_at,
    question.updated_at,
  ]);
  return <Offer key={key} {...props} question={question} reply={reply} posted={posted} />;
}

function Offer({
  chat,
  identity,
  source,
  input,
  question,
  reply,
  posted,
}: Props & { question: Message; reply: Message; posted: boolean }) {
  const call = useCall();
  const pref = useStore(preferences, (s) => s[identity]);
  const automatic = useHas("conversations.suggestion");
  const reviewSupported = useHasAll(backgroundReviewOps);
  const reviews = useOp(
    "agents.background_reviews",
    {},
    {
      enabled: automatic && reviewSupported,
      topics: ["background_reviews", "providers", "agents", "workspaces"],
    },
  );
  const agentId = chat.agent_ids[0]!;
  const profile = useAgents().byId.get(agentId);
  const review: (ReviewStatus & { suggest_in_chat?: boolean }) | undefined = reviews.data;
  const reviewAllowed =
    review?.agent_id === agentId && !!review.selection && !review.needs_consent && !!profile;
  const own =
    profile?.provider_id === reply.provenance?.provider &&
    (!chat.choice?.provider_id || chat.choice.provider_id === profile?.provider_id) &&
    (!chat.choice?.model || chat.choice.model === profile?.model) &&
    (!chat.choice?.effort || chat.choice.effort === profile?.effort);
  const sameAI = profile?.required_ai ? profile.required_ai.provider_id === reply.provenance?.provider : own;
  const canEnable = !reviewSupported || (reviewAllowed && sameAI);
  const reviewBlocked = reviewSupported && reviews.isSuccess && !canEnable;
  const request = { conversation_id: chat.id, question_id: question.id, reply_id: reply.id };
  // A read can only collect a finished offer for this exact pair. A reconnect,
  // remount or another window must never start a model request.
  const offer = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "conversations.suggestion", request, [
      "chat_suggestions",
      "background_reviews",
      "privacy",
      "providers",
      "agents",
      "messages",
      "runs",
    ]),
    enabled: automatic,
    gcTime: 0,
    refetchOnMount: "always",
  });
  const change = useAction("conversations.set_suggestions");
  // Older engines cannot distinguish a local preference from a paid one.
  const settings = offer.data as (ChatSuggestion & { local_only?: boolean }) | undefined;
  const enabled = !!settings?.enabled;
  const local = settings?.local_only === true;
  const showLocal = !offer.error && settings?.local_only !== undefined && (!enabled || local);
  const [manual, set] = useState<string>();
  const [problem, report] = useState<string>();
  const [busy, pending] = useState(false);
  const hide = pref?.last === reply.id;
  const suggestion =
    hide || posted
      ? undefined
      : (manual ?? (!offer.error && !change.isPending && enabled ? offer.data?.text : undefined));
  const close = () => {
    preferences.set((s) => ({ ...s, [identity]: { last: reply.id } }));
    set(undefined);
    report(undefined);
  };
  const ask = async () => {
    if (source.get().text || source.get().files.length || busy) return;
    pending(true);
    try {
      const text = await call("conversations.suggest", request);
      if (text) set(text);
      else report(t("No new question for this reply."));
    } catch (e) {
      report(asError(e).message);
    } finally {
      pending(false);
    }
  };
  const acceptQuestion = () => {
    if (!suggestion || source.get().text || source.get().files.length) return;
    source.set((d) => (d.text || d.files.length ? d : { ...d, text: suggestion }));
    close();
    input.current?.focus();
  };
  useEffect(() => {
    const el = input.current;
    if (!el || !suggestion || hide) return;
    const key = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.repeat ||
        el.getAttribute("aria-expanded") === "true" ||
        source.get().text ||
        source.get().files.length
      )
        return;
      if (event.key !== "Tab" && event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") close();
      else acceptQuestion();
    };
    el.addEventListener("keydown", key);
    return () => el.removeEventListener("keydown", key);
  });
  if ((!posted && hide && !enabled) || (automatic && offer.isPending)) return null;
  const display = !!(suggestion || problem || busy);
  return (
    <div
      className={
        display || enabled || posted
          ? "flex basis-full flex-wrap items-center gap-x-3 gap-y-1 px-1 py-1 text-sm text-mute"
          : "contents text-sm text-mute"
      }
    >
      {busy ? (
        <Spinner label={t("Thinking of a question")} />
      ) : suggestion ? (
        <button
          type="button"
          className="flex min-w-0 flex-1 items-center gap-2 rounded-md bg-inner px-2 py-1.5 text-left text-fg2 hover:bg-hover"
          onClick={acceptQuestion}
          title={t("Add to your draft")}
        >
          <Lightbulb size={15} className="shrink-0" />
          <span className="flex-1 wrap-anywhere">{suggestion}</span>
          <kbd className="rounded border bg-surface px-1 text-xs narrow:hidden">{t("Tab")}</kbd>
        </button>
      ) : problem ? (
        <span role="status">{problem}</span>
      ) : (
        !hide &&
        !posted &&
        !local &&
        (!enabled || reviewBlocked) && (
          <Button kind="ghost" size="sm" className="ml-auto px-1.5! @min-[34rem]:px-2.5!" onClick={ask}>
            <Lightbulb size={14} aria-hidden className="hidden @min-[34rem]:inline" />
            {t("Suggest a follow-up")}
          </Button>
        )
      )}
      {!display && !hide && !posted && !local && (!enabled || reviewBlocked) && (
        <span className="text-xs">{t("One AI request may cost extra.")}</span>
      )}
      {display && <IconButton size="sm" icon={X} label={t("Dismiss suggestion")} onClick={close} />}
      {!busy && automatic && showLocal && (
        <Checkbox
          label={t("Suggest from prices, times and comparisons here without another AI request")}
          checked={local}
          disabled={change.isPending}
          onChange={(value) => {
            if (!value) close();
            const input = { conversation_id: chat.id, enabled: value, local_only: true };
            change.mutate(input);
          }}
        />
      )}
      {!busy && automatic && !local && (display || enabled || pref?.enabled || posted || canEnable) && (
        <div className="flex basis-full flex-wrap items-center gap-x-2 gap-y-1 text-xs">
          {(canEnable || enabled) && (
            <Checkbox
              label={t("Suggest after each reply here")}
              checked={enabled}
              disabled={change.isPending}
              onChange={(value) => {
                if (!value) close();
                change.mutate({ conversation_id: chat.id, enabled: value });
              }}
            />
          )}
          {canEnable ? (
            <span>
              {settings?.local_only !== undefined && t("Skipped if it could cost more than one US cent.")}{" "}
              {review?.suggest_in_chat
                ? t(
                    "Uses one extra AI request even when this chat is closed. Suggestions appear here as agent messages.",
                  )
                : t("Uses one extra AI request even when this chat is closed. Nothing sends automatically.")}
            </span>
          ) : reviews.isSuccess && !reviewAllowed ? (
            <Button kind="ghost" size="sm" onClick={() => goToSetting("experiments")}>
              {t("Set up background reviews for automatic suggestions")}
            </Button>
          ) : reviews.isSuccess && !sameAI ? (
            <span>{t("Automatic suggestions use the same AI as background reviews.")}</span>
          ) : null}
        </div>
      )}
    </div>
  );
}
