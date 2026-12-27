/**
 * Watch a record from where it is shown: any change to it, or one of its dates. Chausar looks every
 * hour and tells once per change, with before and after; it stops when asked.
 */
import { Eye } from "lucide-react";
import type { Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Menu, toast } from "@/kit";
import { useMay } from "@/shell/role";

export function WatchRecord({ o }: { o: Obj }) {
  const may = useMay("watches.save");
  const type = useOp("objects.type_get", { name: o.type });
  const watched = useOp("watches.list", {}, { topics: ["watches"] });
  const save = useAction("watches.save", {
    onSuccess: () => toast(t("Watched. You will hear when it changes.")),
  });
  const remove = useAction("watches.remove", { onSuccess: () => toast(t("No longer watched.")) });
  if (!may || !watched.data) return null;
  const mine = watched.data.filter((w) => w.target === o.id);
  const dates = (type.data?.fields ?? []).filter((f) => f.kind === "date" && !f.removed && o.fields[f.key]);
  if (mine.length) {
    return (
      <Button
        size="sm"
        kind="ghost"
        icon={Eye}
        busy={remove.isPending}
        onClick={() => {
          for (const w of mine) remove.mutate({ id: w.id });
        }}
      >
        {t("Stop watching")}
      </Button>
    );
  }
  const any = () => save.mutate({ subject: o.title, kind: "record", target: o.id });
  if (!dates.length)
    return (
      <Button size="sm" kind="ghost" icon={Eye} busy={save.isPending} onClick={any}>
        {t("Watch for changes")}
      </Button>
    );
  return (
    <Menu
      label={t("Watch")}
      trigger={
        <Button size="sm" kind="ghost" icon={Eye} busy={save.isPending}>
          {t("Watch")}
        </Button>
      }
      items={[
        { label: t("Any change to it"), onSelect: any },
        ...dates.map((f) => ({
          label: t("{date}: when it comes or moves", { date: said(f.title) }),
          onSelect: () =>
            save.mutate({ subject: `${o.title}: ${f.title}`, kind: "due", target: o.id, field: f.key }),
        })),
      ]}
    />
  );
}
