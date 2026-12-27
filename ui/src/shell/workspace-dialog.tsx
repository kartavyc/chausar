import { useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { Field, Input, Segmented } from "@/kit/field";
import { Dialog } from "@/kit/overlay";

export function WorkspaceDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
  onCreated: (id: string) => void;
}) {
  const [name, setName] = useState("");
  const [kind, setKind] = useState<"business" | "personal">("business");
  const create = useAction("workspaces.create", {
    onSuccess: (w) => {
      onOpenChange(false);
      setName("");
      onCreated(w.id);
    },
  });
  const submit = () => name.trim() && create.mutate({ name: name.trim(), kind });
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("New workspace")}
      about={t("Its customers, agents, permissions and money stay separate from your others.")}
      width="sm"
      actions={
        <>
          <Button onClick={() => onOpenChange(false)}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={create.isPending}
            why={!name.trim() && t("Give it a name first")}
            onClick={submit}
          >
            {t("Create")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <Segmented
          label={t("Kind")}
          value={kind}
          onChange={setKind}
          options={[
            { value: "business", label: t("Business") },
            { value: "personal", label: t("Personal") },
          ]}
          className="self-start"
        />
        <Field label={t("Name")}>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} maxLength={80} />
        </Field>
      </form>
    </Dialog>
  );
}
