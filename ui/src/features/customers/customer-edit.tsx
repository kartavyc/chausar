import { useState } from "react";
import type { FieldDef, Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Menu, Select, confirm } from "@/kit";
import { useCan } from "@/shell/role";
import { typed } from "../records/kinds";
import { ReviewEdit, carryEdits, versionConflict } from "./review-edit";
import { tagNames } from "./words";

export function CustomerEdit({ customer }: { customer: Obj }) {
  const kind = useOp("objects.type_get", { name: "customer" }, { topics: ["object_types", "objects"] });
  const may = useCan();
  const [tagsOpen, setTagsOpen] = useState(false);
  const move = useAction("objects.move");
  if (!kind.data || kind.error || kind.data.managed || kind.data.managed_by) return null;
  const steps = kind.data.states?.transitions.filter((step) => step.from === customer.state) ?? [];
  const tags = kind.data.fields.find((f) => f.key === "tags" && f.kind === "multi_select" && typed(f));

  return (
    <>
      {may("objects.move") && steps.length > 0 && (
        <Menu
          label={t("Change status")}
          trigger={
            <Button size="sm" busy={move.isPending}>
              {t("Change status")}
            </Button>
          }
          items={steps.map((step) => {
            const label =
              step.event === "churn" && step.to === "churned"
                ? t("Mark as former customer")
                : step.event === "win_back" && step.to === "active"
                  ? t("Reactivate customer")
                  : t(step.title ?? step.event);
            const target = kind.data?.states?.states.find((state) => state.name === step.to);
            return {
              label,
              disabled: move.isPending,
              onSelect: async () => {
                if (
                  target?.terminal &&
                  !(await confirm({
                    title: label,
                    about: t("This is the end of its steps. It cannot go on from there."),
                    action: label,
                  }))
                )
                  return;
                move.mutate({ id: customer.id, version: customer.version, event: step.event });
              },
            };
          })}
        />
      )}
      {may("objects.update") && tags && (
        <>
          <Button size="sm" onClick={() => setTagsOpen(true)}>
            {t("Edit tags")}
          </Button>
          {tagsOpen && (
            <TagEditor key={customer.id} customer={customer} field={tags} close={() => setTagsOpen(false)} />
          )}
        </>
      )}
    </>
  );
}

function TagEditor({ customer, field, close }: { customer: Obj; field: FieldDef; close: () => void }) {
  const [opened, setOpened] = useState(customer);
  const previous = tagNames(opened.fields.tags);
  const [tags, setTags] = useState(previous);
  const [typed, setTyped] = useState("");
  const save = useAction("objects.update", { quiet: true, onSuccess: close });
  const stale = versionConflict(save.error);
  const draft = typed.trim();
  const values = draft && !tags.includes(draft) ? [...tags, draft] : tags;
  const unchanged = values.length === previous.length && values.every((tag, i) => tag === previous[i]);
  const options = field.options ?? [];
  const remaining = options.filter((tag) => !tags.includes(tag));

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Edit tags")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            type="submit"
            form="customer-tags"
            busy={save.isPending}
            disabled={unchanged || stale}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <form
        id="customer-tags"
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!unchanged && !save.isPending && !stale) {
            save.mutate({ id: customer.id, version: opened.version, fields: { tags: values } });
          }
        }}
      >
        {!!tags.length && (
          <ul className="flex flex-wrap gap-2" aria-label={t("Tags")}>
            {tags.map((tag, index) => (
              <li key={tag} className="flex items-center gap-1 rounded-md border border-line px-2 py-1">
                <span className="wrap-anywhere">{tag}</span>
                <Button
                  size="sm"
                  aria-label={t("Remove tag {tag}", { tag })}
                  onClick={() => setTags(tags.filter((_, i) => i !== index))}
                >
                  {t("Remove")}
                </Button>
              </li>
            ))}
          </ul>
        )}
        {options.length > 0 ? (
          remaining.length > 0 && (
            <Field label={t("Add tag")}>
              <Select
                value={null}
                onChange={(tag) => setTags([...tags, tag])}
                options={remaining.map((tag) => ({ value: tag, label: tag }))}
              />
            </Field>
          )
        ) : (
          <div className="flex items-end gap-2">
            <Field label={t("New tag")} className="min-w-0 flex-1">
              <Input
                autoFocus
                value={typed}
                maxLength={100}
                onChange={(event) => setTyped(event.target.value)}
              />
            </Field>
            <Button
              disabled={!draft || tags.includes(draft)}
              onClick={() => {
                setTags(values);
                setTyped("");
              }}
            >
              {t("Add tag")}
            </Button>
          </div>
        )}
        {stale ? (
          <ReviewEdit
            opened={opened}
            fields={[field]}
            accept={(latest) => {
              setTags(tagNames(carryEdits(opened.fields, { tags }, latest.fields).tags));
              setOpened(latest);
              save.reset();
            }}
          />
        ) : (
          save.error && <ErrorNote error={save.error} />
        )}
      </form>
    </Dialog>
  );
}
