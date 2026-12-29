import { Plus } from "lucide-react";
import { useState } from "react";
import type { Object as Obj } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Segmented, Select, Textarea } from "@/kit";
import { useMay } from "@/shell/role";
import { ReviewEdit, versionConflict } from "./review-edit";
import { waiting } from "./brief-words";

/** Capture a call outcome on the customer already open. Only the form's own words are saved. */
export function AddUpdate({ customer }: { customer: Obj }) {
  const [open, show] = useState(false);
  const may = useMay("objects.create");
  if (!may) return null;
  return (
    <>
      {customer.state === "active" && (
        <Button icon={Plus} size="sm" kind="ghost" onClick={() => show(true)}>
          {t("Add update")}
        </Button>
      )}
      {open && <UpdateForm customer={customer} close={() => show(false)} />}
    </>
  );
}

function UpdateForm({ customer, close }: { customer: Obj; close: () => void }) {
  const [opened, setOpened] = useState(customer);
  const [kind, setKind] = useState("note");
  const [title, rename] = useState("");
  const [body, write] = useState("");
  const [due, date] = useState("");
  const [who, setWho] = useState<string>();
  const save = useAction("objects.create", { quiet: true, onSuccess: close });
  const promise = kind === "commitment";
  const stale = customer.version > opened.version || versionConflict(save.error);
  const ready = !stale && opened.state === "active" && !!title.trim() && (!promise || !!due);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Add an update for {customer}", { customer: opened.title })}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="customer-update" busy={save.isPending} disabled={!ready}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form
        id="customer-update"
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (!ready || save.isPending) return;
          const fields = promise
            ? { title: title.trim(), to: opened.id, due_on: due, ...(who && { waiting_on: who }) }
            : { title: title.trim(), about: [opened.id], ...(body.trim() && { body: body.trim() }) };
          const update = { type: kind, fields, customer_version: opened.version };
          save.mutate(update);
        }}
      >
        <Segmented
          label={t("Record type")}
          value={kind}
          onChange={setKind}
          options={[
            { value: "note", label: t("Note") },
            { value: "commitment", label: t("Commitment") },
          ]}
        />
        <Field label={promise ? t("What was promised") : t("Title")}>
          <Input autoFocus required value={title} onChange={(e) => rename(e.target.value)} />
        </Field>
        {promise ? (
          <>
            <Field label={t("Due date")}>
              <Input required type="date" value={due} onChange={(e) => date(e.target.value)} />
            </Field>
            <Field label={t("Waiting on")} optional>
              <Select
                value={who}
                onChange={setWho}
                options={["us", "customer", "third_party"].map((value) => ({
                  value,
                  label: waiting(value)!,
                }))}
              />
            </Field>
          </>
        ) : (
          <Field label={t("Notes")} optional>
            <Textarea value={body} onChange={(e) => write(e.target.value)} />
          </Field>
        )}
        {stale ? (
          <ReviewEdit
            opened={opened}
            fields={[]}
            update
            accept={(latest) => {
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
