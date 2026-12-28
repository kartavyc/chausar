import { useQueryClient } from "@tanstack/react-query";
import { History } from "lucide-react";
import { useRef, useState } from "react";
import { type Agent, type Input, type Output, useAction, useHasAll, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Select, Textarea, Waiting, full, toast } from "@/kit";

type Snapshot = Output<"agents.instruction_history">;
type Review = { revision: string; current: string; version: Snapshot["versions"][number] };

/** The choice is bound to both texts and to the revision shown when it was selected. */
export function instructionRestore(
  id: string,
  saved: string,
  history: Snapshot | undefined,
  review: Review | undefined,
): Input<"agents.restore_instructions"> | undefined {
  if (
    !review ||
    history?.revision !== review.revision ||
    history.current !== review.current ||
    saved !== review.current ||
    review.version.instructions === review.current ||
    !history.versions.some(
      (v) => v.id === review.version.id && v.instructions === review.version.instructions,
    )
  )
    return;
  return { id, version_id: review.version.id, revision: history.revision };
}

type Props = { agent: Agent; disabled: boolean; onRestored: () => void };

export function InstructionHistory(props: Props) {
  const supported = useHasAll(["agents.instruction_history", "agents.restore_instructions"]);
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (!supported || !online || me.error || me.data?.host_owner !== true || props.agent.state !== "active")
    return null;
  return <Versions {...props} />;
}

function Versions({ agent, disabled, onRestored }: Props) {
  const { id, workspace_id: workspace } = agent;
  const [open, setOpen] = useState(false);
  const [review, setReview] = useState<Review>();
  const trigger = useRef<HTMLButtonElement>(null);
  const submitting = useRef(false);
  const queryClient = useQueryClient();
  const agentKey = ["agents.get", workspace, { id }];
  const history = useOp("agents.instruction_history", { id }, { enabled: open });
  const restore = useAction("agents.restore_instructions", { quiet: true });
  const snapshot = history.data;
  const saved = agent.instructions ?? "";
  const input = instructionRestore(id, saved, snapshot, review);
  const same =
    review &&
    review.version.instructions === saved &&
    review.current === saved &&
    snapshot?.revision === review.revision;
  const stale = restore.error?.code === "conflict" || (review && !same && !input);
  const ready = !disabled && !history.isFetching && !history.error && !restore.isPending;

  function refresh() {
    void history.refetch();
    void queryClient.invalidateQueries({ queryKey: agentKey, exact: true });
  }

  function select(id: string) {
    const version = snapshot?.versions.find((v) => v.id === id);
    if (!ready || !snapshot || !version) return;
    restore.reset();
    setReview({ current: snapshot.current, revision: snapshot.revision, version });
  }

  function confirm() {
    if (!ready || stale || !input || submitting.current) return;
    submitting.current = true;
    restore.mutate(input, {
      onSuccess: (updated) => {
        queryClient.setQueryData<Agent>(agentKey, (cached) =>
          cached && cached.updated_at > updated.updated_at ? cached : updated,
        );
        onRestored();
        setOpen(false);
        toast(t("Instructions restored"));
      },
      onSettled: () => {
        submitting.current = false;
        refresh();
      },
    });
  }

  return (
    <>
      <Button
        ref={trigger}
        size="sm"
        icon={History}
        disabled={disabled}
        onClick={() => {
          setReview(undefined);
          restore.reset();
          refresh();
          setOpen(true);
        }}
      >
        {t("Instruction history")}
      </Button>
      {open && (
        <Dialog
          open
          title={t("Instruction history")}
          onOpenChange={(next) => {
            if (!next && !submitting.current) setOpen(false);
          }}
          returnTo={trigger}
          actions={
            <>
              <Button disabled={restore.isPending} onClick={() => setOpen(false)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={restore.isPending}
                disabled={!ready || !!stale || !input}
                onClick={confirm}
              >
                {t("Restore instructions")}
              </Button>
            </>
          }
        >
          <div className="space-y-3">
            {history.error ? (
              <ErrorNote error={history.error} onRetry={refresh} />
            ) : !snapshot ? (
              <Waiting rows={2} />
            ) : !snapshot.versions.length ? (
              <p className="text-sm text-fg2">{t("No earlier instructions yet.")}</p>
            ) : (
              <Field label={t("Earlier version")}>
                <Select
                  className="w-full"
                  value={stale ? undefined : review?.version.id}
                  onChange={select}
                  disabled={!ready}
                  options={snapshot.versions.map((version, index) => {
                    const vars = { number: snapshot.versions.length - index, date: full(version.created_at) };
                    return {
                      value: version.id,
                      label: version.restored
                        ? t("Version {number}, replaced by a restore on {date}", vars)
                        : t("Version {number}, changed on {date}", vars),
                    };
                  })}
                />
              </Field>
            )}
            {review && (
              <>
                <InstructionText label={t("Current instructions")} text={review.current} />
                <InstructionText label={t("Earlier instructions")} text={review.version.instructions} />
              </>
            )}
            {stale ? (
              <p role="alert">{t("Instructions changed elsewhere. Choose a version again to review it.")}</p>
            ) : same ? (
              <p role="status">{t("These instructions are already saved.")}</p>
            ) : restore.error ? (
              <ErrorNote error={restore.error} />
            ) : null}
          </div>
        </Dialog>
      )}
    </>
  );
}

function InstructionText({ label, text }: { label: string; text: string }) {
  return (
    <Field label={label} hint={text === "" ? t("Empty field") : undefined}>
      <Textarea readOnly rows={3} maxRows={8} dir="auto" value={text} />
    </Field>
  );
}
