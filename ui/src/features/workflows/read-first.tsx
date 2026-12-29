import { type ReactNode, useState } from "react";
import { useAction, useOp } from "@/engine";
import { MediaPrices, hasMedia } from "../workflow-media/cost";
import { hasStepAI, StepAIReview } from "./step-ai";
import { notOwners } from "./hands";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Load, toast } from "@/kit";

/**
 * Somebody else wrote it, and the yes makes it the owner's own: so all of it stands here first, as
 * the engine reads it, and the yes is for exactly that.
 */
export function ReadFirst({
  title,
  about,
  busy,
  action,
  onYes,
  onClose,
  children,
}: {
  title: string;
  about?: string;
  busy: boolean;
  action: string;
  /** Left out while there is nothing to read yet. */
  onYes?: () => void;
  onClose: () => void;
  children: ReactNode;
}) {
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={title}
      about={
        about ??
        t("Someone else wrote this. Read it before you say yes: then it is yours, with all you may do.")
      }
      width="lg"
      actions={
        <>
          <Button onClick={onClose}>{t("Not now")}</Button>
          <Button
            kind="primary"
            busy={busy}
            why={onYes ? undefined : t("It is not read yet.")}
            onClick={onYes}
          >
            {action}
          </Button>
        </>
      }
    >
      {children}
    </Dialog>
  );
}

/** What it does, a line each, whole: nothing is cut short here. */
export function Reads({ lines }: { lines: string[] }) {
  return (
    <ul aria-label={t("What it does")} className="flex flex-col gap-2">
      {lines.map((l, i) => (
        <li key={i} className="whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
          {said(l)}
        </li>
      ))}
    </ul>
  );
}

/** A workflow, or one version of it, read and then made live. */
export function ReadWorkflow({
  id,
  version,
  expected,
  onClose,
}: {
  id: string;
  version?: number;
  expected: string;
  onClose: () => void;
}) {
  const q = useOp("workflows.get", { id, version: version ?? null }, { topics: ["workflows", "providers"] });
  const v = q.data;
  const review =
    v && "step_ai_review" in v && typeof v.step_ai_review === "string" ? v.step_ai_review : undefined;
  // A refetch must not silently substitute a new login under the same account ID.
  const [seen, setSeen] = useState<string>();
  if (review && !seen && !q.isFetching) setSeen(review);
  const same =
    v &&
    v.id === id &&
    v.hash === expected &&
    (version == null || v.shown_version === version) &&
    (!seen || !review || seen === review);
  const media = v && hasMedia(v.definition);
  const ai = v && (hasStepAI(v.definition) || (!media && !notOwners(v.hands)));
  const publish = useAction("workflows.publish", {
    onSuccess: () => {
      toast({ title: t("It is live, and it is yours now."), tone: "done" });
      onClose();
    },
  });
  return (
    <ReadFirst
      title={t('Make "{title}" live?', { title: v?.title ?? "" })}
      about={
        v && !notOwners(v.hands)
          ? ai
            ? t("Review the steps and their AI settings before publishing.")
            : t("Review the steps and media costs before publishing.")
          : undefined
      }
      action={t("Make it live")}
      busy={publish.isPending}
      onYes={
        same &&
        !q.isFetching &&
        !q.error &&
        (!hasStepAI(v.definition) || !!review) &&
        !v.problems.some((p) => p.severity === "error")
          ? () => {
              const input = {
                id,
                version: v.shown_version,
                hash: v.hash,
                read: true,
                step_ai_review: review,
              };
              publish.mutate(input);
            }
          : undefined
      }
      onClose={onClose}
    >
      <Load query={q}>
        {(x) =>
          same ? (
            <>
              <MediaPrices settings={x.definition.settings} steps={x.definition.nodes} />
              {ai && <StepAIReview def={x.definition} />}
              {x.problems
                .filter((p) => p.severity === "error")
                .map((p, i) => (
                  <p key={i} role="alert">
                    {said(p.message)} {said(p.fix)}
                  </p>
                ))}
              <Reads lines={x.reads} />
            </>
          ) : (
            <p role="alert">{said("The selected workflow version has changed. Review it again.")}</p>
          )
        }
      </Load>
    </ReadFirst>
  );
}
