/** Asking for a change in words. What comes back is shown as a list of differences before it is used. */
import { useEffect, useEffectEvent, useState } from "react";
import type { WorkflowDraft, WorkflowDrafted } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, ErrorNote, Status, Textarea } from "@/kit";
import { Link } from "@/shell/router";
import { Proposal } from "./proposal";
import { problemWords } from "./tool-input-words";
import { said } from "@/i18n/said";
import { latestDraft } from "./agent-focus";
import { hasInlineCredential, sameValue } from "./drafts";
import { type Def, defOf } from "./model";
import { Side } from "./side";
import { Problems } from "./step-panel";

export type Request = { id: string; base: Def; prompt: string; run?: string };

export function AskSide({
  request,
  remember,
  blocked,
  workflow,
  def,
  run,
  onUse,
  onDraft,
  onClose,
}: {
  workflow: string;
  request?: Request;
  remember: (next?: Request) => void;
  blocked: boolean;
  def: Def;
  /** A run that went wrong, when the change is meant to put it right. */
  run?: string;
  onUse: (def: Def) => void;
  onDraft: (base: Def, draft: WorkflowDraft | null) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState(
    request?.prompt ?? (run ? t("Put right what went wrong in this run.") : ""),
  );
  const id = request?.id;
  const base = request?.base ?? def;
  const [writing, setWriting] = useState(!!id);
  const ask = useAction("workflows.draft", {
    onSuccess: (d, input) => {
      onDraft(def, null);
      remember({ id: d.id, base: input.definition as Def, prompt: d.prompt, run });
      setWriting(d.state === "writing");
    },
  });
  const credential = hasInlineCredential(def);
  const stale = blocked || !sameValue(base, def);
  const send = () => {
    if (!credential && text.trim() && !ask.isPending && !writing) {
      ask.mutate({ prompt: text.trim(), id: workflow, definition: def, run_id: run });
    }
  };
  const discard = () => {
    remember();
    setWriting(false);
    onDraft(base, null);
  };
  return (
    <Side title={t("Change it in words")} onClose={onClose}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        <Textarea
          autoFocus
          aria-label={t("What should be different?")}
          placeholder={t("For example: ask me first when the amount is over 10,000")}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <Button
          type="submit"
          kind={id ? "plain" : "primary"}
          className="self-start"
          busy={ask.isPending || writing}
          why={
            credential
              ? t("Remove the sign-in value from the workflow. Use a saved secret instead.")
              : text.trim()
                ? undefined
                : t("Write what should be different.")
          }
        >
          {id ? t("Ask again") : t("Suggest a change")}
        </Button>
      </form>
      {id && (
        <Drafting
          key={id}
          id={id}
          onDraft={(draft) => {
            setWriting(draft?.state === "writing");
            onDraft(base, draft);
          }}
          className="mt-5 border-t border-line pt-4"
        >
          {(d) => (
            <div className="mt-3 flex flex-col gap-4 wrap-anywhere">
              <p className="whitespace-pre-wrap">{d.draft.explanation}</p>
              <Questions list={d.draft.questions} />
              {stale && (
                <p role="alert" className="text-sm text-wait-strong">
                  {t(
                    "The workflow changed while the agent was writing. Ask again to review a fresh suggestion.",
                  )}
                </p>
              )}
              <Proposal draft={d} base={base} stale={stale} />
              {d.draft.problems.length > 0 && <Problems list={d.draft.problems.map(problemWords)} />}
              {d.state === "ready" && (
                <>
                  <div className="flex flex-wrap gap-2">
                    <Button
                      kind="primary"
                      disabled={stale || ask.isPending}
                      why={!d.draft.changes.length ? t("Nothing would be different.") : undefined}
                      onClick={() => {
                        onUse(defOf(d.draft.definition));
                        discard();
                        setText("");
                      }}
                    >
                      {t("Use this")}
                    </Button>
                    <Button disabled={ask.isPending} onClick={discard}>
                      {t("Leave it as it was")}
                    </Button>
                  </div>
                  <p className="text-sm text-mute">
                    {t("“Use this” saves a draft. You can undo the change.")}
                  </p>
                </>
              )}
            </div>
          )}
        </Drafting>
      )}
    </Side>
  );
}

export function Questions({ list }: { list: string[] }) {
  if (!list.length) return null;
  return (
    <section>
      <h3 className="font-medium">{t("For you to decide")}</h3>
      <ul className="mt-1 list-disc pl-5 text-fg2">
        {list.map((q) => (
          <li key={q}>{q}</li>
        ))}
      </ul>
    </section>
  );
}

/** A draft while it is written, and what came of it. */
export function Drafting({
  id,
  className,
  children,
  onDraft,
}: {
  id: string;
  className?: string;
  onDraft?: (draft: WorkflowDraft | null) => void;
  children: (d: WorkflowDraft & { draft: WorkflowDrafted }) => React.ReactNode;
}) {
  const q = useOp("workflows.draft_get", { id }, { topics: ["workflow_drafts"] });
  const cancel = useAction("workflows.draft_cancel", {
    onSuccess: (stopped) => setLatest((old) => latestDraft(old, stopped, id)),
  });
  const [latest, setLatest] = useState<WorkflowDraft | undefined>(() =>
    q.data?.id === id ? q.data : undefined,
  );
  const [seen, setSeen] = useState(q.data);
  if (q.data !== seen) {
    setSeen(q.data);
    if (q.data) setLatest((old) => latestDraft(old, q.data!, id));
  }
  const report = useEffectEvent((draft: WorkflowDraft | null) => onDraft?.(draft));
  useEffect(() => {
    if (latest || q.error) report(latest ?? null);
  }, [latest, q.error]);
  const d = latest;
  return (
    <div className={className} aria-live="polite">
      {q.error && <ErrorNote error={q.error} onRetry={() => void q.refetch()} />}
      {d?.state === "writing" && (
        <div className="flex flex-wrap items-center gap-3">
          <Status tone={d.waiting ? "needs" : "working"}>
            {d.waiting ? t("Waiting for your AI") : t(d.doing ?? "Writing it")}
          </Status>
          {!d.waiting && (
            <span className="text-sm text-mute">
              <Elapsed since={d.created_at} />
            </span>
          )}
          <Button size="sm" busy={cancel.isPending} onClick={() => cancel.mutate({ id })}>
            {t("Stop")}
          </Button>
          {d.waiting && (
            <p className="basis-full text-fg2">
              {said(d.waiting)} {t("It goes on by itself when that is put right.")}{" "}
              <Link to="/settings/ai" className="underline underline-offset-2">
                {t("AI settings")}
              </Link>
            </p>
          )}
        </div>
      )}
      {d?.state === "cancelled" && <p className="text-mute">{t("Stopped.")}</p>}
      {d?.error && <ErrorNote error={d.error} />}
      {(d?.state === "writing" || d?.state === "ready") && d.draft && children({ ...d, draft: d.draft })}
    </div>
  );
}
