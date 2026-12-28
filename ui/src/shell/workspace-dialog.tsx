import { useState } from "react";
import type { WorkspaceKind } from "@/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { opQuery, useAction, useEngine, type Output } from "@/engine";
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
  const [kind, setKind] = useState<WorkspaceKind>("business");
  const engine = useEngine();
  const cache = useQueryClient();
  const create = useAction("workspaces.create", {
    onSuccess: (w) => {
      // Gate reads the unscoped list. If it still lacks this workspace, it will
      // select and remember a different one before the create event arrives.
      const { queryKey } = opQuery(engine, null, "workspaces.list", {});
      void cache.cancelQueries({ queryKey });
      cache.setQueryData<Output<"workspaces.list">>(queryKey, (all) =>
        !all || all.some((space) => space.id === w.id) ? all : [...all, w],
      );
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
        <WorkspaceFields name={name} setName={setName} kind={kind} setKind={setKind} />
      </form>
    </Dialog>
  );
}

export function WorkspaceFields({
  name,
  setName,
  kind,
  setKind,
  disabled,
}: {
  name: string;
  setName: (name: string) => void;
  kind: WorkspaceKind;
  setKind: (kind: WorkspaceKind) => void;
  disabled?: boolean;
}) {
  return (
    <>
      <Segmented
        label={t("Kind")}
        value={kind}
        onChange={setKind}
        options={[
          { value: "business", label: t("Business"), disabled },
          { value: "personal", label: t("Personal"), disabled },
        ]}
        className="self-start"
      />
      <Field label={t("Name")}>
        <Input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          maxLength={80}
          disabled={disabled}
        />
      </Field>
    </>
  );
}
