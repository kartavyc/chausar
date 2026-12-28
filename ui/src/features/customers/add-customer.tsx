/** Capture the contact details needed to open a customer or lead record. */
import { Plus } from "lucide-react";
import { type FormEvent, useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input } from "@/kit";
import { openPanel } from "@/shell/panel";
import { placeOf } from "../records/kinds";
import { LeadSourceSelect } from "./lead-source";

const blank = { name: "", phone: "", email: "", address: "", city: "", company: "", source: "" };

export function AddCustomer({ type, sources }: { type: "customer" | "lead"; sources: string[] }) {
  const lead = type === "lead";
  const title = lead ? t("Add a lead") : t("Add a customer");
  const [open, setOpen] = useState(false);
  const [f, setF] = useState(blank);
  const add = useAction("objects.create", {
    quiet: true,
    onSuccess: (o) => {
      setOpen(false);
      setF(blank);
      openPanel(placeOf(o), o.id);
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!f.name.trim() || add.isPending) return;
    // Only what was filled in: an empty text would be saved as a value.
    const fields = Object.fromEntries(
      Object.entries(f)
        .filter(([, v]) => v.trim())
        .map(([k, v]) => [k, v.trim()]),
    );
    add.mutate({ type, fields });
  };
  const set = (k: keyof typeof f) => (e: { target: { value: string } }) =>
    setF({ ...f, [k]: e.target.value });
  return (
    <>
      <Button icon={Plus} onClick={() => setOpen(true)}>
        {title}
      </Button>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={title}
        actions={
          <>
            <Button onClick={() => setOpen(false)}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              type="submit"
              form="add-customer"
              busy={add.isPending}
              why={!f.name.trim() && t("Type a name first")}
            >
              {t("Add")}
            </Button>
          </>
        }
      >
        <form id="add-customer" onSubmit={submit} className="flex flex-col gap-3">
          <Field label={t("Name")}>
            <Input autoFocus required value={f.name} onChange={set("name")} />
          </Field>
          <Field label={t("Phone")}>
            <Input type="tel" inputMode="tel" value={f.phone} onChange={set("phone")} />
          </Field>
          <Field label={t("Email")}>
            <Input type="email" value={f.email} onChange={set("email")} />
          </Field>
          {lead ? (
            <>
              <Field label={t("Company")} optional>
                <Input value={f.company} onChange={set("company")} />
              </Field>
              {sources.length > 0 && (
                <Field label={t("Source")} optional>
                  <LeadSourceSelect
                    value={f.source || null}
                    sources={sources}
                    onChange={(value) => setF({ ...f, source: value ?? "" })}
                  />
                </Field>
              )}
            </>
          ) : (
            <>
              <Field label={t("Address")}>
                <Input autoComplete="street-address" value={f.address} onChange={set("address")} />
              </Field>
              <Field label={t("City")}>
                <Input value={f.city} onChange={set("city")} />
              </Field>
            </>
          )}
          {add.error && <ErrorNote error={add.error} />}
        </form>
      </Dialog>
    </>
  );
}
