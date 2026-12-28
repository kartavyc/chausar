import { useState, useRef, useLayoutEffect } from "react";
import {
  type Agent,
  type AgentUpdate,
  EngineError,
  useOperations,
  asError,
  useAction,
  useCall,
} from "@/engine";
import { toastError } from "@/kit/toast";
import { InstructionFile } from "./instruction-file";
import { SpokenText } from "@/features/chat/spoken-text";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Textarea, toast } from "@/kit";

type Name = "name" | "role" | "description" | "instructions" | "personality" | "folder";
type Edit = { before: string; text: string; initial?: string };
type Props = { a: Agent; field: Name; label: string; hint?: string; className?: string; inherited?: boolean };

// Capture the displayed value on focus, including when it was blank. Never
// substitute a later value as the basis of somebody's in-progress edit.
export function ProfileField({ a, field, label, hint, className, inherited }: Props) {
  const call = useCall();
  const change = useAction("agents.update", { quiet: true });
  const schema = useOperations().data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [draft, edit] = useState<Edit>();
  const [conflict, compare] = useState<Agent>();
  const [error, report] = useState<EngineError>();
  const [checking, wait] = useState(false);
  const current = [change.data, conflict].reduce<Agent>(
    (best, next) =>
      next?.id === a.id && next.workspace_id === a.workspace_id && next.updated_at >= best.updated_at
        ? next
        : best,
    a,
  );
  const saved = current[field] ?? "";
  // An inherited style can mask the lead's built-in sentence. Compare writes
  // against the stored text, but don't turn an untouched blank into an edit.
  const displayed = inherited && current.lead && current[field] === a[field] ? "" : saved;
  // Freeze the reviewed version. Do not authorize a third edit that arrived during review.
  const reviewed = conflict?.[field] ?? "";
  const pending = change.isPending || checking;
  const clear = () => {
    edit(undefined);
    compare(undefined);
    report(undefined);
  };
  const save = async (before: string, proposal = draft) => {
    if (!proposal || pending) return;
    const text = proposal.text.trim();
    if (text === before || (field === "name" && !text)) {
      clear();
      return;
    }
    const expected = `expected_${field}` as const;
    if (schema?.properties && !schema.properties[expected]) {
      report(
        new EngineError({
          code: "unavailable",
          message: t("Update Chausar on the computer hosting this workspace before saving this edit."),
        }),
      );
      return;
    }
    const input: AgentUpdate = { id: a.id, [field]: text, [expected]: before };
    report(undefined);
    try {
      const result = await change.mutateAsync(input);
      edit((prev) => (prev === proposal ? undefined : prev && { ...prev, before: result[field] ?? "" }));
      compare(undefined);
      toast(t("Saved"));
    } catch (e) {
      const issue = asError(e);
      if (!mounted.current) {
        toastError(issue);
        return;
      }
      if (issue.code !== "conflict") {
        report(issue);
        return;
      }
      // Compare against an authoritative field, even if the local query missed
      // an event. A second change during review is checked again by the engine.
      wait(true);
      try {
        const latest = await call("agents.get", { id: a.id });
        if (!mounted.current) {
          toastError(issue);
          return;
        }
        if (latest.id === a.id && latest.workspace_id === a.workspace_id && (latest[field] ?? "") !== before)
          compare(latest);
        else report(issue);
      } catch (err) {
        report(asError(err));
      } finally {
        wait(false);
      }
    }
  };
  const write = (text: string) => edit((prev) => ({ ...prev, before: prev?.before ?? saved, text }));
  const props = {
    value: draft?.text ?? displayed,
    readOnly: pending,
    onFocus: () => edit((prev) => prev ?? { before: saved, text: displayed, initial: displayed }),
    onBlur: () => {
      if (!draft || pending || conflict || error) return;
      if (draft.text === (draft.initial ?? draft.before)) clear();
      else void save(draft.before);
    },
  };
  const update = (e: { target: { value: string } }) => write(e.target.value);
  return (
    <div className={className}>
      <Field label={label} optional={field === "folder"} hint={hint}>
        {field === "instructions" ? (
          <SpokenText rows={8} write={write} {...props} />
        ) : field === "personality" ? (
          <Textarea rows={3} {...props} onChange={update} />
        ) : (
          <Input maxLength={field === "folder" ? 40 : undefined} {...props} onChange={update} />
        )}
      </Field>
      {field === "personality" && inherited === false && saved && !conflict && !error && (
        <Button
          className="mt-2"
          size="sm"
          disabled={pending || (!!draft && (draft.text !== draft.before || draft.before !== saved))}
          onClick={() => {
            const reset = { before: saved, text: "" };
            edit(reset);
            void save(saved, reset);
          }}
        >
          {t("Use workspace style")}
        </Button>
      )}
      {field === "instructions" && (
        <InstructionFile
          key={a.workspace_id + "-" + a.id}
          agent={current}
          disabled={pending || !!conflict || !!error || (!!draft && draft.text !== draft.before)}
          onRestored={change.reset}
          apply={(text, before) => {
            const proposed = { text, before };
            edit(proposed);
            void save(before, proposed);
          }}
        />
      )}
      {draft && (conflict || error) && (
        <div className="mt-2 space-y-2 rounded-lg border border-line bg-inner p-3 text-sm">
          {error && <ErrorNote error={error} />}
          {conflict && (
            <>
              <p role="alert" className="font-medium">
                {t("This field changed elsewhere. Your edit is still above.")}
              </p>
              <p className="text-fg2">{t("Saved version")}</p>
              <p dir="auto" className="max-h-36 overflow-auto whitespace-pre-wrap wrap-anywhere">
                {reviewed || t("Empty field")}
              </p>
            </>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" disabled={pending} onClick={clear}>
              {conflict ? t("Use saved text") : t("Discard edit")}
            </Button>
            <Button
              size="sm"
              disabled={pending || (field === "name" && !draft.text.trim())}
              onClick={() => void save(conflict ? reviewed : draft.before)}
            >
              {conflict ? t("Save my text") : t("Try again")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
