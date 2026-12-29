import { PenLine } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { InboxDraftBlock, ReplySuggestion, ThreadView } from "@/contracts";
import { asError, type EngineError, useCall, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Textarea } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { ReplyFacts } from "./facts";

function reason(block: InboxDraftBlock) {
  switch (block) {
    case "automatic":
      return t("Draft help skips automatic replies, delivery reports and mailing lists.");
    case "group":
      return t("Draft help is available for direct messages only.");
    case "delivery_pending":
      return t("Check the earlier send before asking for another reply.");
    case "account":
      return t("Check the connected account before asking for a draft.");
    case "no_contact":
      return t("This person cannot be contacted.");
    case "no_incoming":
      return t("Draft help needs an incoming message to answer.");
    case "not_open":
      return null;
  }
}

type Request = { revision: string; agent: string; initial: string };

export function Suggest({
  view,
  currentKey,
  hasText,
  busy,
  insert,
}: {
  view: ThreadView;
  currentKey: string;
  hasText: boolean;
  busy: boolean;
  insert: (reply: string, revision: string) => void;
}) {
  const may = useMay("inbox.suggest");
  const { byId, lead } = useAgents();
  const agent = view.thread.assigned_agent ? byId.get(view.thread.assigned_agent) : lead;
  const ready = agent?.state === "active" && !agent.hidden ? agent : null;
  const [request, start] = useState<Request>();
  const [factsRevision, include] = useState<string>();
  const facts = useOp(
    "inbox.reply_facts",
    { id: view.thread.id },
    { enabled: !!request && may, topics: ["inbox", "connections"] },
  );
  const staleFacts = !!factsRevision && (facts.isError || facts.data?.revision !== factsRevision);
  const [guidance, guide] = useState("");
  const [preview, show] = useState<ReplySuggestion>();
  const [pending, wait] = useState(false);
  const [error, fail] = useState<EngineError>();
  const lock = useRef<AbortController | null>(null);
  const call = useCall();
  const changed =
    request &&
    (view.reply_revision !== request.revision || ready?.id !== request.agent || !may || staleFacts);
  useEffect(
    () => () => {
      lock.current?.abort();
      lock.current = null;
    },
    [changed],
  );
  if (!may) return null;
  if (!request) {
    if (view.draft_block) {
      const notice = reason(view.draft_block);
      return notice && <p className="text-sm text-mute">{notice}</p>;
    }
    if (!ready)
      return (
        <p className="text-sm text-mute">
          {t("Choose an active agent in conversation details for draft help.")}
        </p>
      );
    return (
      <div>
        <Button
          size="sm"
          icon={PenLine}
          disabled={busy}
          onClick={() => start({ revision: view.reply_revision, agent: ready.id, initial: currentKey })}
        >
          {t("Ask for a draft")}
        </Button>
      </div>
    );
  }
  const discard = () => {
    lock.current?.abort();
    lock.current = null;
    start(undefined);
    include(undefined);
    guide("");
    show(undefined);
    fail(undefined);
    wait(false);
  };
  const ask = async (short = false) => {
    if (!request || changed || lock.current) return;
    const controller = new AbortController();
    lock.current = controller;
    wait(true);
    fail(undefined);
    try {
      const result = await call(
        "inbox.suggest",
        {
          thread_id: view.thread.id,
          agent_id: request.agent,
          reply_revision: request.revision,
          ...(factsRevision && { facts_revision: factsRevision }),
          guidance: short ? guidance + "\nUse one or two short sentences." : guidance,
        },
        controller.signal,
      );
      if (!controller.signal.aborted && result.reply_revision === request.revision) show(result);
    } catch (e) {
      if (!controller.signal.aborted) fail(asError(e));
    } finally {
      if (lock.current === controller) {
        lock.current = null;
        wait(false);
      }
    }
  };
  const edited = currentKey !== request.initial;
  return (
    <section
      className="flex min-w-0 flex-col gap-3 rounded-lg border border-line bg-inner p-3 text-sm"
      aria-label={t("Draft help")}
    >
      {changed ? (
        <p role="status">
          {staleFacts
            ? t("Reply facts changed. Discard this suggestion and review the latest facts.")
            : t("The conversation or agent changed. Check the messages and ask again.")}
        </p>
      ) : (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="font-medium wrap-anywhere">
              {t("Draft with {agent}", { agent: agentName(agent) })}
            </p>
            {preview && canOpen("run") && (
              <Button size="sm" kind="ghost" onClick={() => openPanel("run", preview.run_id)}>
                {t("View agent work")}
              </Button>
            )}
          </div>
          <p className="text-fg2">
            {t(
              "Your AI gets the subject, up to 12 recent messages and your instructions. Files and unsent drafts stay out. The work is recorded here. Nothing is sent to the recipient.",
            )}
          </p>
          {facts.isError ? (
            <p role="status">{t("Account facts are unavailable. You can still draft without them.")}</p>
          ) : (
            facts.data && (
              <ReplyFacts
                id={view.thread.id}
                value={facts.data}
                disabled={pending}
                included={!!factsRevision}
                choose={(on) => {
                  include(on ? facts.data?.revision : undefined);
                  show(undefined);
                  fail(undefined);
                }}
                refresh={() => void facts.refetch()}
              />
            )
          )}
          {preview && (
            <div aria-live="polite" className="flex flex-col gap-2 wrap-anywhere">
              <p>{preview.summary}</p>
              {preview.question && (
                <p className="font-medium">{t("A question for you") + " · " + preview.question}</p>
              )}
              <div className="rounded-md border border-line bg-surface p-3">
                <p className="mb-1 text-xs text-mute">{t("Suggested reply")}</p>
                <p className="whitespace-pre-wrap">{preview.reply}</p>
              </div>
            </div>
          )}
          <Field
            label={preview ? t("Clarify or change the reply") : t("Instructions for the agent (optional)")}
          >
            <Textarea
              rows={2}
              maxLength={1400}
              disabled={pending}
              placeholder={t("Add a detail or describe the tone you want")}
              value={guidance}
              onChange={(e) => guide(e.target.value)}
            />
          </Field>
          {pending && <p role="status">{t("{agent} is preparing a reply", { agent: agentName(agent) })}</p>}
          {error && <ErrorNote error={error} />}
          {edited && (
            <p role="status">
              {t("Your reply changed. Discard this suggestion to keep editing or ask again.")}
            </p>
          )}
        </>
      )}
      <div className="flex flex-wrap gap-2">
        {!changed && !edited && (
          <>
            {preview && (
              <Button
                size="sm"
                disabled={pending || busy}
                onClick={() => {
                  insert(preview.reply, preview.reply_revision);
                  discard();
                }}
              >
                {hasText ? t("Replace my draft") : t("Use and edit")}
              </Button>
            )}
            <Button size="sm" busy={pending} disabled={busy} onClick={() => void ask()}>
              {error ? t("Try again") : preview ? t("Ask again") : t("Suggest a reply")}
            </Button>
            {preview && (
              <Button size="sm" disabled={pending || busy} onClick={() => void ask(true)}>
                {t("Ask for a shorter reply")}
              </Button>
            )}
          </>
        )}
        <Button size="sm" kind="ghost" onClick={discard}>
          {pending && !changed ? t("Cancel") : t("Discard suggestion")}
        </Button>
      </div>
    </section>
  );
}
