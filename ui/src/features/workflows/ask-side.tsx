/** Asking for a change in words. What comes back is shown as a list of differences before it is used. */
import { useEffect, useEffectEvent, useState } from "react";
import type { WorkflowDraft } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, ErrorNote, Status, Textarea } from "@/kit";
import { Link } from "@/shell/router";
import { Changes } from "./changes";
import { latestDraft } from "./agent-focus";
import { hasInlineCredential, sameValue } from "./drafts";
import { type Def, defOf } from "./model";
import { Side } from "./side";
import { Problems } from "./step-panel";

export function AskSide({
  workflow,
  def,
  run,
  onUse,
  onDraft,
  onClose,
}: {
  workflow: string;
  def: Def;
  /** A run that went wrong, when the change is meant to put it right. */
  run?: string;
  onUse: (def: Def) => void;
  onDraft: (base: Def, draft: WorkflowDraft | null) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState(run ? t("Put right what went wrong in this run.") : "");
  const [id, setId] = useState<string | null>(null);
  const [base, setBase] = useState(def);
  const ask = useAction("workflows.draft", { onSuccess: (d) => setId(d.id) });
  const credential = hasInlineCredential(def);
  const send = () => {
    if (!credential && text.trim() && !ask.isPending) {
      setId(null);
      setBase(def);
      onDraft(def, null);
      ask.mutate({ prompt: text.trim(), id: workflow, definition: def, run_id: run });
    }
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
          busy={ask.isPending}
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
          onDraft={(draft) => onDraft(base, draft)}
          className="mt-5 border-t border-line pt-4"
        >
          {(d) =>
            d.draft && (
              <div className="flex flex-col gap-4">
                <p className="whitespace-pre-wrap">{d.draft.explanation}</p>
                <Questions list={d.draft.questions} />
                <section>
                  <h3 className="font-medium">{t("What would change")}</h3>
                  <Changes list={d.draft.changes} />
                </section>
                {d.draft.problems.length > 0 && <Problems list={d.draft.problems} />}
                <div className="flex flex-wrap gap-2">
                  <Button
                    kind="primary"
                    why={
                      !sameValue(base, def)
                        ? t(
                            "The workflow changed while the agent was writing. Ask again to review a fresh suggestion.",
                          )
                        : d.draft.changes.length
                          ? undefined
                          : t("Nothing would be different.")
                    }
                    onClick={() => {
                      if (d.draft) onUse(defOf(d.draft.definition));
                      setId(null);
                      onDraft(base, null);
                      setText("");
                    }}
                  >
                    {t("Use this")}
                  </Button>
                  <Button
                    onClick={() => {
                      setId(null);
                      onDraft(base, null);
                    }}
                  >
                    {t("Leave it as it was")}
                  </Button>
                </div>
                <p className="text-sm text-mute">{t("You can undo it afterwards.")}</p>
              </div>
            )
          }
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
  children: (d: WorkflowDraft) => React.ReactNode;
}) {
  const q = useOp("workflows.draft_get", { id }, { topics: ["workflow_drafts"] });
  const cancel = useAction("workflows.draft_cancel");
  const [latest, setLatest] = useState<WorkflowDraft | undefined>(() =>
    q.data?.id === id ? q.data : undefined,
  );
  const [seen, setSeen] = useState(q.data);
  if (q.data !== seen) {
    setSeen(q.data);
    if (q.data) setLatest((old) => latestDraft(old, q.data!, id));
  }
  const report = useEffectEvent((draft: WorkflowDraft) => onDraft?.(draft));
  useEffect(() => {
    if (latest) report(latest);
  }, [latest]);
  const d = latest;
  return (
    <div className={className} aria-live="polite">
      {q.error && <ErrorNote error={q.error} />}
      {d?.state === "writing" && (
        <div className="flex flex-wrap items-center gap-3">
          <Status tone={d.waiting ? "needs" : "working"}>
            {d.waiting ? t("Waiting for your AI") : (d.doing ?? t("Writing it"))}
          </Status>
          {!d.waiting && (
            <span className="text-sm text-mute">
              <Elapsed since={d.created_at} />
            </span>
          )}
          <Button size="sm" onClick={() => cancel.mutate({ id })}>
            {t("Stop")}
          </Button>
          {d.waiting && (
            <p className="basis-full text-fg2">
              {d.waiting} {t("It goes on by itself when that is put right.")}{" "}
              <Link to="/settings/ai" className="underline underline-offset-2">
                {t("AI settings")}
              </Link>
            </p>
          )}
        </div>
      )}
      {d?.state === "writing" && d.draft && (
        <section className="mt-3">
          <h3 className="font-medium">{t("Changes the agent is considering")}</h3>
          <Changes list={d.draft.changes} />
        </section>
      )}
      {d?.state === "cancelled" && <p className="text-mute">{t("Stopped.")}</p>}
      {d?.state === "failed" && d.error && <ErrorNote error={d.error} />}
      {d?.state === "ready" && children(d)}
    </div>
  );
}
