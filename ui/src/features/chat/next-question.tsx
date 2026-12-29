import { MoreAction, type ComposerMore } from "./composer-more";
import { useQuery } from "@tanstack/react-query";
import { Lightbulb, X } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useId, useState } from "react";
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
import { Button, Dialog, IconButton, Popover, Spinner, store, useStore } from "@/kit";
import { useOwner } from "@/shell/role";
import { hasContents, type DraftStore } from "./drafts";
import { isReviewSuggestion } from "./parts";

// A previous local opt-in never authorises paid work with the app closed.
// Remember dismissals on this device, never the words of an offer.
type Preference = { last?: string };
const preferences = store<Record<string, Preference>>("chausar.next-question", {});

type Props = {
  more?: ComposerMore;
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
  more,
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
  const canEnable = !reviewSupported || (reviews.isSuccess && reviewAllowed && sameAI);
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
  const change = useAction("conversations.set_suggestions", {
    onSuccess: () => offer.refetch(),
  });
  const [open, show] = useState(false);
  const cost = useId();
  const automaticCost = useId();
  const localHint = useId();
  // Older engines cannot distinguish a local preference from a paid one.
  const settings = (offer.error ? undefined : offer.data) as
    (ChatSuggestion & { local_only?: boolean }) | undefined;
  const enabled = !!settings?.enabled;
  const local = settings?.local_only === true;
  const showLocal = settings?.local_only !== undefined && (!enabled || local);
  const [manual, set] = useState<string>();
  const [problem, report] = useState<string>();
  const [busy, pending] = useState(false);
  const hide = pref?.last === reply.id;
  const suggestion = posted
    ? undefined
    : (manual ?? (!hide && !offer.error && enabled ? settings?.text : undefined));
  const close = () => {
    if (suggestion) preferences.set((s) => ({ ...s, [identity]: { last: reply.id } }));
    set(undefined);
    report(undefined);
  };
  const ask = async () => {
    if (hasContents(source.get()) || busy || change.isPending) return;
    show(false);
    report(undefined);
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
    if (!suggestion || hasContents(source.get())) return;
    source.set((d) => (hasContents(d) ? d : { ...d, text: suggestion }));
    close();
    input.current?.focus();
  };
  useEffect(() => {
    const el = input.current;
    if (!el || !suggestion || open) return;
    const key = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.repeat ||
        el.getAttribute("aria-expanded") === "true" ||
        el.hasAttribute("aria-activedescendant") ||
        hasContents(source.get())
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
  if (automatic && offer.isPending) return null;
  const mayAsk = !hide && !posted && !suggestion && !local && (!enabled || reviewBlocked);
  const configure = (value: boolean, localOnly: boolean) => {
    change.mutate(
      { conversation_id: chat.id, enabled: value, ...(localOnly && { local_only: true }) },
      {
        onSuccess: () => {
          if (!value) {
            close();
            show(false);
          }
        },
      },
    );
  };
  const state = local
    ? t("Local suggestions on")
    : enabled
      ? reviewBlocked
        ? t("Automatic AI suggestions paused")
        : t("Automatic AI suggestions on")
      : t("Suggest a follow-up");
  return (
    <>
      {(automatic || mayAsk) && (
        <FollowUp more={more} open={open} show={show} state={state} enabled={enabled} local={local}>
          {automatic && offer.error ? (
            <div className="space-y-2">
              <p role="alert">{asError(offer.error).message}</p>
              <Button size="sm" busy={offer.isFetching} onClick={() => void offer.refetch()}>
                {t("Try again")}
              </Button>
            </div>
          ) : (
            <>
              {automatic && showLocal && (
                <div className="space-y-1">
                  <label className="flex min-h-6 items-center gap-2 font-medium">
                    <input
                      type="checkbox"
                      className="size-4 shrink-0 accent-accent-strong"
                      aria-describedby={localHint}
                      checked={local}
                      disabled={busy || change.isPending}
                      onChange={(e) => configure(e.currentTarget.checked, true)}
                    />
                    {t("Local follow-ups")}
                  </label>
                  <p id={localHint} className="pl-6 text-xs text-fg2">
                    {t("Use prices, times and comparisons in future replies without another AI request.")}
                  </p>
                </div>
              )}
              {mayAsk && (
                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3">
                  <p id={cost} className="min-w-[min(8rem,100%)] flex-1 text-xs text-fg2">
                    {t("One AI request may cost extra.")}
                  </p>
                  <Button size="sm" aria-describedby={cost} disabled={busy || change.isPending} onClick={ask}>
                    {t("Ask AI once")}
                  </Button>
                </div>
              )}
              {automatic && !local && (
                <div className="space-y-2 border-t border-line pt-3">
                  {canEnable && (
                    <p id={automaticCost} className="text-xs text-fg2">
                      {review?.suggest_in_chat
                        ? t(
                            "Uses one extra AI request even when this chat is closed. Suggestions appear here as agent messages.",
                          )
                        : t(
                            "Uses one extra AI request even when this chat is closed. Nothing sends automatically.",
                          )}{" "}
                      {settings?.local_only !== undefined &&
                        t("Skipped if it could cost more than one US cent.")}
                    </p>
                  )}
                  {(canEnable || enabled) && (
                    <label className="flex min-h-6 items-center gap-2 font-medium">
                      <input
                        type="checkbox"
                        className="size-4 shrink-0 accent-accent-strong"
                        aria-describedby={canEnable ? automaticCost : undefined}
                        checked={enabled}
                        disabled={busy || change.isPending}
                        onChange={(e) => configure(e.currentTarget.checked, false)}
                      />
                      {t("Suggest after each reply here")}
                    </label>
                  )}
                  {reviews.isSuccess && !reviewAllowed && reviewSupported ? (
                    <button
                      type="button"
                      className="text-left text-xs font-medium text-accent-text hover:underline"
                      onClick={() => goToSetting("experiments")}
                    >
                      {t("Set up background reviews for automatic suggestions")}
                    </button>
                  ) : reviewBlocked ? (
                    <p className="text-fg2">
                      {t("Automatic suggestions use the same AI as background reviews.")}
                    </p>
                  ) : reviews.error ? (
                    <>
                      <p role="alert">{asError(reviews.error).message}</p>
                      <Button size="sm" busy={reviews.isFetching} onClick={() => void reviews.refetch()}>
                        {t("Try again")}
                      </Button>
                    </>
                  ) : reviewSupported && reviews.isPending ? (
                    <Spinner label={t("Loading")} />
                  ) : null}
                </div>
              )}
            </>
          )}
        </FollowUp>
      )}
      {(busy || suggestion || problem) && (
        <div className="flex min-w-0 basis-full items-center gap-2 py-1 text-sm text-fg2">
          {busy ? (
            <span role="status" className="flex items-center gap-2">
              <Spinner /> {t("Thinking of a question")}
            </span>
          ) : (
            <>
              {suggestion ? (
                <button
                  type="button"
                  className="anim-rise flex min-w-0 flex-1 items-center gap-2 rounded-lg bg-inner px-3 py-2 text-left transition-colors hover:bg-hover"
                  onClick={acceptQuestion}
                  title={t("Add to your draft")}
                  aria-keyshortcuts="Tab"
                >
                  <Lightbulb size={15} aria-hidden className="shrink-0" />
                  <span className="min-w-0 flex-1 wrap-anywhere" aria-live="polite">
                    {suggestion}
                  </span>
                  <kbd className="rounded border bg-surface px-1 text-xs narrow:hidden">{t("Tab")}</kbd>
                </button>
              ) : (
                <span role="status" className="min-w-0 flex-1 wrap-anywhere">
                  {problem}
                </span>
              )}
              <IconButton
                size="sm"
                icon={X}
                label={t("Dismiss suggestion")}
                onClick={() => {
                  close();
                  input.current?.focus();
                }}
              />
            </>
          )}
        </div>
      )}
    </>
  );
}

function FollowUp({
  more,
  open,
  show,
  state,
  enabled,
  local,
  children,
}: {
  more?: ComposerMore;
  open: boolean;
  show: (value: boolean) => void;
  state: string;
  enabled: boolean;
  local: boolean;
  children: ReactNode;
}) {
  const stateId = useId();
  if (more)
    return (
      <>
        {enabled && !local && <span className="px-1 py-1 text-xs text-fg2">{state}</span>}
        <MoreAction
          more={more}
          slot="suggest"
          icon={Lightbulb}
          label={t("Suggest a follow-up")}
          hint={enabled ? state : undefined}
          onSelect={() => show(true)}
        />
        {open && (
          <Dialog
            open
            onOpenChange={show}
            title={enabled ? state : t("Follow-up suggestion")}
            returnTo={more.trigger}
          >
            <div className="space-y-3 text-sm wrap-anywhere">{children}</div>
          </Dialog>
        )}
      </>
    );
  return (
    <Popover
      side="top"
      align="end"
      label={t("Follow-up suggestion")}
      open={open}
      onOpenChange={show}
      className="w-80 max-w-[calc(100vw-1rem)] space-y-3 rounded-xl! p-4! text-sm wrap-anywhere"
      trigger={
        <Button
          kind="ghost"
          size="sm"
          aria-label={t("Suggest a follow-up")}
          aria-describedby={enabled ? stateId : undefined}
          title={state}
          className="ml-auto w-8 px-0! text-xs! aria-expanded:bg-hover touch:w-10 @min-[36rem]:w-auto! @min-[36rem]:px-2!"
        >
          <Lightbulb size={15} strokeWidth={1.75} aria-hidden fill={enabled ? "currentColor" : "none"} />
          <span className="hidden @min-[36rem]:inline">{t("Suggest a follow-up")}</span>
          {enabled && (
            <span id={stateId} className="sr-only">
              {state}
            </span>
          )}
        </Button>
      }
    >
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-base font-semibold">{enabled ? state : t("Follow-up suggestion")}</h3>
        <IconButton
          icon={X}
          label={t("Close")}
          size="sm"
          plainTip
          onClick={() => show(false)}
          onKeyDown={(event) => {
            // Focus reaches this button before the popover's document listener on some Macs.
            if (
              event.key !== "Escape" ||
              event.defaultPrevented ||
              event.nativeEvent.isComposing ||
              event.keyCode === 229
            )
              return;
            event.preventDefault();
            show(false);
          }}
        />
      </div>
      {children}
    </Popover>
  );
}
