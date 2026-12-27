/** A retry continues the original work with its original answers. A trial starts
 * from the manual form, with a reviewed saved version and no previous results. */
import { FlaskConical } from "lucide-react";
import { useRef, useState } from "react";
import type { WorkflowDefinition, WorkflowField, WorkflowRunView, WorkflowView } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { Form, unfilled, type Answers } from "./question";

function manual(def: WorkflowDefinition, id: string) {
  return def.nodes?.some(
    (n) => n.id === id && n.kind === "trigger" && (n.config?.on ?? "manual") === "manual",
  );
}

// Never copy hidden trigger data or attachments. Free text and lists can contain private
// correspondence or recipients. Only carry known simple answers to the very same field.
function startingValues(run: WorkflowRunView, fields: WorkflowField[]): Answers {
  const input = run.input;
  if (!input || typeof input !== "object" || Array.isArray(input)) return {};
  const values: Answers = Object.fromEntries(
    fields.filter((f) => f.kind !== "file" && f.default != null).map((f) => [f.id, f.default]),
  );
  for (const field of fields) {
    const old = run.definition.inputs?.find((f) => f.id === field.id);
    if (
      !old ||
      old.kind !== field.kind ||
      old.label !== field.label ||
      old.help !== field.help ||
      old.required !== field.required ||
      JSON.stringify(old.options) !== JSON.stringify(field.options) ||
      JSON.stringify(old.default) !== JSON.stringify(field.default) ||
      !Object.hasOwn(input, field.id)
    )
      continue;
    const value = (input as Answers)[field.id];
    if ((field.kind === "number" || field.kind === "integer") && typeof value === "number")
      values[field.id] = value;
    if (field.kind === "yes_no" && typeof value === "boolean") values[field.id] = value;
    if (field.kind === "choice" && typeof value === "string" && field.options?.includes(value))
      values[field.id] = value;
  }
  return values;
}

export function AnotherTrial({ run }: { run: WorkflowRunView }) {
  const [open, setOpen] = useState(false);
  const can = useCan();
  const available = useHasAll(["workflows.get", "workflows.run"]);
  const ws = useWorkspace();
  const id = run.workflow_id;
  const trigger = run.trigger_node;
  if (
    !id ||
    !trigger ||
    ws.id !== run.workspace_id ||
    run.parent_step_id ||
    !run.definition.inputs?.length ||
    !manual(run.definition, trigger) ||
    !available ||
    !can("workflows.get") ||
    !can("workflows.run")
  )
    return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        <FlaskConical size={14} />
        {t("Try different inputs")}
      </Button>
      {open && <Trial key={run.id} id={id} trigger={trigger} run={run} close={() => setOpen(false)} />}
    </>
  );
}

function Trial({
  id,
  trigger,
  run,
  close,
}: {
  id: string;
  trigger: string;
  run: WorkflowRunView;
  close: () => void;
}) {
  const recent = useOp("workflows.get", { id });
  const live = recent.data?.live_version ?? undefined;
  const older = useOp(
    "workflows.get",
    { id, version: live },
    { enabled: !!live && live !== recent.data?.shown_version },
  );
  const query = live && live !== recent.data?.shown_version ? older : recent;
  const current = query.data;
  // Keep the reviewed form mounted if a new live version needs a second fetch or
  // the connection drops. The original answers must still be there to copy.
  const [review, setReview] = useState<WorkflowView>();
  const matched =
    current &&
    current.id === id &&
    current.workspace_id === run.workspace_id &&
    current.shown_version === (live ?? recent.data?.version) &&
    query.isSuccess &&
    recent.isSuccess;
  if (!review && matched) setReview(current);
  if (review) {
    const fresh =
      !!matched &&
      current.hash === review.hash &&
      current.shown_version === review.shown_version &&
      current.state === review.state &&
      recent.data?.live_version === review.live_version;
    return <Review source={run} trigger={trigger} view={review} fresh={fresh} close={close} />;
  }
  const error = recent.error ?? query.error;
  return (
    <Dialog open title={t("Try different inputs")} onOpenChange={(v) => !v && close()}>
      {error ? <ErrorNote error={error} /> : <Waiting rows={3} />}
    </Dialog>
  );
}

function Review({
  source,
  trigger,
  view,
  fresh,
  close,
}: {
  source: WorkflowRunView;
  trigger: string;
  view: WorkflowView;
  fresh: boolean;
  close: () => void;
}) {
  const fields = view.definition.inputs ?? [];
  const [initial] = useState(() => startingValues(source, fields));
  const [values, setValues] = useState(initial);
  const [problem, setProblem] = useState("");
  const submitted = useRef<{ input: Answers; key: string } | null>(null);
  const run = useAction("workflows.run", { quiet: true });
  const valid = manual(view.definition, trigger) && fields.length > 0 && view.state !== "archived";
  const ready = valid && fresh;
  const changed = fields
    .filter((f) => JSON.stringify(values[f.id]) !== JSON.stringify(initial[f.id]))
    .map((f) => f.label || f.id);
  function start() {
    if (run.isPending || !ready) return;
    const gap = unfilled(fields, values) ?? fields.find((f) => f.default != null && values[f.id] == null);
    if (gap) return setProblem(t("Fill in “{field}” first.", { field: gap.label || gap.id }));
    if (submitted.current?.input !== values) submitted.current = { input: values, key: crypto.randomUUID() };
    run.mutate(
      {
        id: view.id,
        version: view.shown_version,
        expected_hash: view.hash,
        trigger_node: trigger,
        input: values,
        dry_run: true,
        key: submitted.current.key,
      },
      {
        onSuccess: (result) => {
          close();
          go("/workflows/runs/" + result.id);
        },
      },
    );
  }
  return (
    <Dialog
      open
      title={t("Try different inputs")}
      onOpenChange={(v) => !v && !run.isPending && close()}
      about={t(
        "Start a separate trial from the beginning. Lookups are real. Messages, payments and other changes stay in preview.",
      )}
      actions={
        <>
          <Button disabled={run.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          {valid && (
            <Button kind="primary" busy={run.isPending} disabled={!ready} onClick={start}>
              {t("Start trial")}
            </Button>
          )}
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          start();
        }}
      >
        <div className="rounded-lg border border-line bg-surface p-3">
          <div className="font-medium">{view.title}</div>
          <p className="text-sm text-fg2">
            {view.live_version
              ? t("Published version {v}", { v: view.shown_version })
              : t("Saved draft {v}", { v: view.shown_version })}
          </p>
          {source.version !== view.shown_version && (
            <p className="mt-1 text-sm">{t("The earlier run used a different version.")}</p>
          )}
        </div>
        {!valid ? (
          <p role="alert">{t("This workflow or its start form is no longer available.")}</p>
        ) : (
          <>
            <p className="text-sm text-fg2">
              {t("Check the form defaults and any numbers or choices kept from the earlier run.")}
            </p>
            <Form
              fields={fields}
              value={values}
              onChange={(v) => {
                setValues(v);
                setProblem("");
              }}
            />
            {changed.length > 0 && (
              <p className="text-sm text-fg2">
                {t("Edited fields · {names}", { names: changed.join(", ") })}
              </p>
            )}
            {!ready && (
              <p role="alert">{t("The workflow changed. Reopen this trial to review the new version.")}</p>
            )}
            {problem && <p role="alert">{problem}</p>}
            {ready && run.error && <ErrorNote error={run.error} />}
          </>
        )}
      </form>
    </Dialog>
  );
}
