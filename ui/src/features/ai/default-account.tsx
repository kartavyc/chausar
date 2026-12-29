import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction } from "@/engine";
import type { Choice } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { works } from "./ask";
import { ModelPick } from "./model-pick";

// Changing a sign-in affects every workspace. Keep the old account and model
// together until the owner has checked both parts of the new choice.
export function DefaultAccount({
  account,
  list,
  close,
}: {
  account: Provider;
  list: Provider[];
  close: () => void;
}) {
  const [choice, change] = useState<Choice>({ provider_id: account.id });
  const client = useQueryClient();
  const save = useAction("providers.set_default", {
    quiet: true,
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["providers.choices"] });
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      close();
    },
  });
  const current = list.find((p) => p.id === account.id);
  const changed =
    !current ||
    !works(current) ||
    current.account !== account.account ||
    current.backup_revision !== account.backup_revision ||
    current.work_revision !== account.work_revision ||
    (choice.model && !current.models.some((m) => m.id === choice.model));
  return (
    <Dialog
      open
      width="sm"
      title={t("Choose a model for {name}", { name: account.name })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          {!changed && (
            <Button
              kind="primary"
              busy={save.isPending}
              onClick={() =>
                save.mutate({
                  id: account.id,
                  model: choice.model ?? undefined,
                  effort: choice.effort ?? undefined,
                })
              }
            >
              {t("Set as default")}
            </Button>
          )}
        </>
      }
    >
      {changed ? (
        <p role="alert">{t("The list or your usual AI changed. Choose again.")}</p>
      ) : (
        <div className="space-y-4">
          {account.account && (
            <p className="font-medium wrap-anywhere">
              {t("Account · {account}", { account: account.account })}
            </p>
          )}
          <ModelPick
            fixedAccount
            list={[current]}
            value={choice}
            onChange={change}
            disabled={save.isPending}
          />
          <p className="text-sm text-fg2">
            {t("This choice applies across workspaces when no other AI is selected.")}
          </p>
          {save.error && <ErrorNote error={save.error} />}
        </div>
      )}
    </Dialog>
  );
}
