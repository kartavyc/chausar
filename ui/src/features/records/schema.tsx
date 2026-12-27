/** Making the records fit the business: a new kind of record, or one more field on a kind. */
import { type FormEvent, useState } from "react";
import type { FieldDef, TypeDef, TypeSave } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Textarea } from "@/kit";
import { KIND_WORDS, NEW_FIELD_KINDS } from "./kinds";

/** `Delivery date` becomes `delivery_date`, and never clashes with a key already taken. */
export function keyFor(title: string, taken: string[]): string {
  const base =
    title
      .toLowerCase()
      .normalize("NFKD")
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .replace(/^[0-9]+/, "") || "field";
  let key = base;
  for (let n = 2; taken.includes(key); n++) key = `${base}_${n}`;
  return key;
}

const asSave = (k: TypeDef, fields: FieldDef[]): TypeSave => ({
  name: k.name,
  title: k.title,
  plural: k.plural,
  icon: k.icon ?? null,
  fields,
  states: k.states ?? null,
  actions: k.actions ?? [],
  title_field: k.title_field,
  origin: k.origin ?? null,
  managed_by: k.managed_by ?? null,
  change_with: k.change_with ?? null,
  version: k.version ?? null,
});

export function AddField({ kind, close }: { kind: TypeDef; close: () => void }) {
  const [title, setTitle] = useState("");
  const [as, setAs] = useState<string>("text");
  const [options, setOptions] = useState("");
  const save = useAction("objects.type_save", { quiet: true, onSuccess: close });
  const choices = as === "select" || as === "multi_select";
  const list = options
    .split("\n")
    .map((o) => o.trim())
    .filter(Boolean);
  const lacking =
    (!title.trim() && t("Give the field a name first")) ||
    (choices && list.length < 2 && t("Write at least two choices, one on each line")) ||
    false;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (lacking) return;
    const field = {
      key: keyFor(
        title,
        kind.fields.map((f) => f.key),
      ),
      title: title.trim(),
      kind: as,
      ...(choices ? { options: list } : {}),
    } as FieldDef;
    save.mutate(asSave(kind, [...kind.fields, field]));
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Add a field to {kind}", { kind: kind.title.toLowerCase() })}
      about={t("Every {kind} gets it, empty to start with. Nothing already written is changed.", {
        kind: kind.title.toLowerCase(),
      })}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="add-field" busy={save.isPending} why={lacking}>
            {t("Add field")}
          </Button>
        </>
      }
    >
      <form id="add-field" onSubmit={submit} className="flex flex-col gap-3">
        <Field label={t("What it is called")}>
          <Input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label={t("What goes in it")}>
          <Select
            value={as}
            onChange={setAs}
            options={NEW_FIELD_KINDS.map((k) => ({ value: k, label: KIND_WORDS[k]?.() ?? k }))}
          />
        </Field>
        {choices && (
          <Field label={t("The choices")} hint={t("One on each line.")}>
            <Textarea value={options} onChange={(e) => setOptions(e.target.value)} />
          </Field>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </form>
    </Dialog>
  );
}

export function NewKind({ close, done }: { close: () => void; done: (name: string) => void }) {
  const [title, setTitle] = useState("");
  const [plural, setPlural] = useState("");
  const save = useAction("objects.type_save", { quiet: true, onSuccess: (k) => (close(), done(k.name)) });
  const lacking = !title.trim() && t("Give it a name first");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (lacking) return;
    save.mutate({
      name: keyFor(title, []),
      title: title.trim(),
      plural: plural.trim() || `${title.trim()}s`,
      icon: null,
      fields: [{ key: "name", title: t("Name"), kind: "text", required: true } as FieldDef],
      title_field: "name",
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Add a kind of record")}
      about={t(
        "For something you keep track of that Chausar does not have yet, such as equipment, vehicles or permits. Add its fields afterwards.",
      )}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="new-kind" busy={save.isPending} why={lacking}>
            {t("Add")}
          </Button>
        </>
      }
    >
      <form id="new-kind" onSubmit={submit} className="flex flex-col gap-3">
        <Field label={t("What one of them is called")} hint={t("For example: Vehicle")}>
          <Input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label={t("What several are called")} optional hint={t("For example: Vehicles")}>
          <Input value={plural} onChange={(e) => setPlural(e.target.value)} />
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </form>
    </Dialog>
  );
}
