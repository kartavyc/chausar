/** Run any operation by hand. The engine's own schema makes the form; the engine's own answer is shown. */
import { useMemo, useState } from "react";
import type { Effect, OperationInfo } from "@/contracts";
import { type EngineError, type OpName, asError, useCall } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "@/kit/button";
import { Code } from "@/kit/code";
import { Dialog } from "@/kit/overlay";
import { FormFields, fieldsOf, useForm } from "@/kit/schema-form";
import { ErrorNote } from "@/kit/states";
import { Status } from "@/kit/status";

const effects: Record<Effect, string> = {
  read: "Looks something up",
  fetch: "Looks something up outside Chausar",
  write: "Changes something in Chausar",
  act: "Does something on this computer",
  delete: "Deletes something for good",
  send: "Sends something to someone",
  publish: "Makes something public",
  spend: "Spends money",
  admin: "Changes what is allowed",
};

export function OperationDialog({ op, onClose }: { op: OperationInfo; onClose: () => void }) {
  const fields = useMemo(() => fieldsOf(op.input_schema), [op]);
  const form = useForm(fields);
  const call = useCall();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Pick<EngineError, "message" | "recovery"> | null>(null);
  const [out, setOut] = useState<unknown>(undefined);
  const run = async () => {
    setError(null);
    try {
      const input = form.read();
      setBusy(true);
      setOut((await call(op.name as OpName, input as never)) ?? null);
    } catch (e) {
      setError(e instanceof Error && e.name === "Error" ? { message: e.message } : asError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={said(op.title)}
      about={`${t(effects[op.effect])}. ${op.description === op.title ? "" : op.description}`}
      actions={
        <>
          <Button onClick={onClose}>{out === undefined ? t("Cancel") : t("Close")}</Button>
          <Button kind={out === undefined ? "primary" : "plain"} busy={busy} onClick={() => void run()}>
            {out === undefined ? t("Run") : t("Run again")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          void run();
        }}
      >
        <FormFields fields={fields} form={form} />
        <button type="submit" hidden />
      </form>
      {error && <ErrorNote className="mt-4" error={error} />}
      {out !== undefined && (
        <div className="mt-4">
          <Status tone="done">{t("Done")}</Status>
          {out !== null && <Code value={out} className="mt-2" />}
        </div>
      )}
    </Dialog>
  );
}
