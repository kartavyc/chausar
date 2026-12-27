/** Ways of looking at a kind of record that are kept: the words searched for, the filters and the order. */
import { Bookmark, BookmarkPlus } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Filter, Object as Obj, Sort } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Menu } from "@/kit";
import { useMay } from "@/shell/role";

export type Look = { search: string; filters: Filter[]; sort: Sort | null };

export type View = { id: string; name: string; look: Look };

/** The views kept for one kind of record, oldest first. */
export function useViews(kind: string) {
  const q = useOp(
    "objects.query",
    {
      type: "saved_view",
      where: [{ field: "of", op: "eq", value: kind }],
      sort: [{ field: "created_at", dir: "asc" }],
      limit: 100,
    },
    { topics: ["objects"] },
  );
  const views: View[] = (q.data?.rows ?? []).map((o: Obj) => ({
    id: o.id,
    name: o.title,
    look: {
      search: typeof o.fields.search === "string" ? o.fields.search : "",
      filters: Array.isArray(o.fields.filters) ? (o.fields.filters as Filter[]) : [],
      sort: Array.isArray(o.fields.sort) ? ((o.fields.sort[0] as Sort | undefined) ?? null) : null,
    },
  }));
  return views;
}

const same = (a: Look, b: Look) => JSON.stringify(a) === JSON.stringify(b);

export function ViewsMenu({ kind, now, onOpen }: { kind: string; now: Look; onOpen: (l: Look) => void }) {
  const views = useViews(kind);
  const [saving, setSaving] = useState(false);
  const may = useMay("objects.create");
  const drop = useAction("objects.archive");
  const here = views.find((v) => same(v.look, now));
  return (
    <>
      <Menu
        label={t("Saved views")}
        align="start"
        trigger={
          <Button icon={Bookmark} size="sm">
            {here ? here.name : t("Views")}
          </Button>
        }
        items={[
          { heading: views.length ? t("Your views") : t("No saved views yet") },
          ...views.map((v) => ({
            label: v.name,
            checked: here?.id === v.id,
            onSelect: () => onOpen(v.look),
          })),
          "separator" as const,
          {
            label: t("Save this view"),
            icon: BookmarkPlus,
            disabled: !may,
            hint: may ? undefined : t("Only people who can add records can do this"),
            onSelect: () => setSaving(true),
          },
          views.length > 0 &&
            may && {
              label: t("Remove a view"),
              items: views.map((v) => ({
                label: v.name,
                danger: true,
                onSelect: () => drop.mutate({ id: v.id }),
              })),
            },
        ]}
      />
      {saving && <SaveView kind={kind} now={now} close={() => setSaving(false)} />}
    </>
  );
}

function SaveView({ kind, now, close }: { kind: string; now: Look; close: () => void }) {
  const [name, setName] = useState("");
  const save = useAction("objects.create", { quiet: true, onSuccess: close });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    save.mutate({
      type: "saved_view",
      fields: {
        name: name.trim(),
        of: kind,
        ...(now.search ? { search: now.search } : {}),
        filters: now.filters,
        sort: now.sort ? [now.sort] : [],
      },
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Save this view")}
      about={t("Keeps the words searched for, the filters and the order, so you can open it again.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            type="submit"
            form="save-view"
            busy={save.isPending}
            why={!name.trim() && t("Give it a name first")}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="save-view" onSubmit={submit} className="flex flex-col gap-3">
        <Field label={t("Name")}>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </form>
    </Dialog>
  );
}
