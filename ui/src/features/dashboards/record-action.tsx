/** A configured cell is just an editor for a visible field. No package supplies
 * the operation, button text, record ID or value to write. */
import { useState, type RefObject } from "react";
import type { FieldDef, Object as Row, PageListGrant, TypeDef } from "@/contracts";
import { useAction } from "@/engine";
import { Button, Dialog, ErrorNote, Field, Select, toast } from "@/kit";
import { t } from "@/i18n";
import { Value } from "../records/value";

export function actions(kind: TypeDef, fields: FieldDef[]) {
  if (kind.builtin || kind.managed || kind.managed_by || kind.change_with) return [];
  return fields.filter((f) => f.kind === "boolean" || (f.kind === "select" && f.options?.length));
}

export type Selection = {
  row: Row;
  grant?: PageListGrant;
  field: FieldDef;
  schema: TypeDef["version"];
  /** A destination already picked on the board. It is still only a proposal. */
  to?: string;
  /** Puts back what the last saved change replaced, through the same review. */
  undo?: boolean;
};

export function ReviewCell({
  selection,
  current,
  close,
  saved,
  returnTo,
}: {
  selection: Selection;
  current: boolean;
  close: () => void;
  saved?: (record: Row) => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const { row, field } = selection;
  const was = row.fields[field.key];
  const flag = field.kind === "boolean";
  const only = (selection.grant as (PageListGrant & { edit_value?: unknown }) | undefined)?.edit_value;
  const [next, choose] = useState(
    only != null ? String(only) : (selection.to ?? (flag ? String(!was) : String(was ?? ""))),
  );
  const available = flag
    ? [
        { value: "true", label: t("Yes") },
        { value: "false", label: t("No") },
      ]
    : (field.options ?? []).map((v) => ({ value: v, label: v }));
  const options = only == null ? available : available.filter((option) => option.value === String(only));
  const value = flag ? next === "true" : next;
  const direct = useAction("objects.update", {
    quiet: true,
    onSuccess: (record) => {
      saved?.(record);
      close();
      toast(t("Record updated"));
    },
  });
  const shared = useAction("dashboards.page_update_record", {
    quiet: true,
    onSuccess: () => {
      close();
      toast(t("Record updated"));
    },
  });
  const save = selection.grant ? shared : direct;
  const stale = !current || save.error?.code === "conflict";
  const valid = !stale && value !== was && options.some((o) => o.value === next);
  return (
    <Dialog
      open
      returnTo={returnTo}
      title={t("Change {field} for {name}", { field: field.title, name: row.title || t("Untitled") })}
      onOpenChange={(open) => {
        if (!open && !save.isPending) close();
      }}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={!valid}
            onClick={() => {
              if (!valid || save.isPending) return;
              if (selection.grant) {
                shared.mutate({
                  grant: selection.grant,
                  record_id: row.id,
                  record_version: row.version,
                  value,
                });
              } else {
                direct.mutate({ id: row.id, version: row.version, fields: { [field.key]: value } });
              }
            }}
          >
            {t("Save change")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-baseline justify-between gap-3 rounded-lg bg-inner p-3 text-sm">
          <span className="text-mute">{t("Current value")}</span>
          <Value f={field} v={was} />
        </div>
        <Field label={t("New value")}>
          <Select value={next} onChange={choose} options={options} disabled={stale || save.isPending} />
        </Field>
        <p className="text-sm text-fg2">
          {t("This changes the original record for everyone. It may no longer match this table’s filters.")}
        </p>
        {stale ? (
          <p role="alert">{t("This record or table changed. Close this review and choose again.")}</p>
        ) : save.error ? (
          <ErrorNote error={save.error} />
        ) : null}
      </div>
    </Dialog>
  );
}
