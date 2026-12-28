import { type ReactNode } from "react";
import { useAction, useOp } from "@/engine";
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
  onClose,
}: {
  id: string;
  version?: number;
  onClose: () => void;
}) {
  const q = useOp("workflows.get", { id, version: version ?? null });
  const v = q.data;
  const publish = useAction("workflows.publish", {
    onSuccess: () => {
      toast({ title: t("It is live, and it is yours now."), tone: "done" });
      onClose();
    },
  });
  return (
    <ReadFirst
      title={t('Make "{title}" live?', { title: v?.title ?? "" })}
      action={t("Make it live")}
      busy={publish.isPending}
      onYes={
        v && !q.isFetching
          ? () => publish.mutate({ id, version: v.shown_version, hash: v.hash, read: true })
          : undefined
      }
      onClose={onClose}
    >
      <Load query={q}>{(x) => <Reads lines={x.reads} />}</Load>
    </ReadFirst>
  );
}
