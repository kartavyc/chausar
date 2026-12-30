import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction, useOperations } from "@/engine";
import type { Choice } from "@/contracts";
import { useBusinessName } from "./where";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { hasRoute } from "@/features/start/route";
import { works } from "./ask";
import { ModelPick } from "./model-pick";
import { sameAi } from "./required";

// Share the same account review for changing a model in place and switching
// accounts. Older servers do not understand the optional transaction guard.
export function useDefaultChoice(done?: () => void) {
  const client = useQueryClient();
  const schema = useOperations().data?.get("providers.set_default")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const guarded = !!schema?.properties?.reviewed;
  const [mismatch, setMismatch] = useState(false);
  const refresh = async () => {
    await Promise.all(
      ["providers.list", "providers.choices"].map((queryKey) =>
        client.invalidateQueries({ queryKey: [queryKey] }),
      ),
    );
  };
  const save = useAction("providers.set_default", {
    quiet: true,
    onSuccess: async (result, input) => {
      const matches = sameAi(result.default, {
        provider_id: input.id,
        model: input.model,
        effort: input.effort,
      });
      setMismatch(!matches);
      await refresh();
      if (matches) done?.();
    },
  });
  const submit = (p: Provider, choice: Choice) => {
    if (save.isPending || !works(p) || p.id !== choice.provider_id || (guarded && !p.backup_revision)) return;
    setMismatch(false);
    save.mutate(
      {
        id: p.id,
        model: choice.model ?? undefined,
        effort: choice.effort ?? undefined,
        ...(guarded ? { reviewed: p.backup_revision } : {}),
      },
      { onError: () => void refresh() },
    );
  };
  const error = mismatch ? (
    <p role="alert">{t("The list or your usual AI changed. Choose again.")}</p>
  ) : (
    save.error && <ErrorNote error={save.error} />
  );
  return { refresh, submit, pending: save.isPending, guarded, error };
}

// Changing a sign-in affects every workspace. Keep the old account and model
// together until the owner has checked both parts of the new choice.
export function DefaultAccount({
  account,
  list,
  close,
  refreshing,
}: {
  account: Provider;
  list: Provider[];
  close: () => void;
  refreshing: boolean;
}) {
  const business = useBusinessName();
  const [choice, change] = useState<Choice>({ provider_id: account.id });
  const save = useDefaultChoice(close);
  const current = list.find((p) => p.id === account.id);
  const changed =
    !current ||
    !works(current) ||
    current.default ||
    current.name !== account.name ||
    current.account !== account.account ||
    current.backup_revision !== account.backup_revision ||
    current.work_revision !== account.work_revision ||
    current.continuity?.account_revision !== account.continuity?.account_revision ||
    (save.guarded && !current.backup_revision) ||
    (choice.model && !current.models.some((m) => m.id === choice.model));
  const valid = current && hasRoute(current, choice);
  return (
    <Dialog
      open
      width="sm"
      title={t("Choose a model for {name}", { name: account.name })}
      onOpenChange={(open) => !open && !save.pending && close()}
      actions={
        <>
          <Button disabled={save.pending} onClick={close}>
            {t("Cancel")}
          </Button>
          {!changed && (
            <Button
              kind="primary"
              busy={save.pending}
              disabled={refreshing || !valid}
              onClick={() => save.submit(current, choice)}
            >
              {t("Set as default")}
            </Button>
          )}
        </>
      }
    >
      {save.pending ? (
        <p role="status">{t("Saving your usual AI…")}</p>
      ) : changed ? (
        <p role="alert">{t("The list or your usual AI changed. Choose again.")}</p>
      ) : (
        <div className="space-y-4 wrap-anywhere">
          <div>
            <p className="font-medium">{t("Workspace: {name}", { name: business })}</p>
            {account.account && <p>{t("Account · {account}", { account: account.account })}</p>}
          </div>
          <ModelPick fixedAccount list={[current]} value={choice} onChange={change} disabled={save.pending} />
          {!valid && <p role="status">{t("Choose a listed model before saving.")}</p>}
          <p className="text-sm text-fg2">
            {t("This choice applies across workspaces when no other AI is selected.")}{" "}
            {t("Workspace access and approvals stay the same.")}
          </p>
          {save.error}
        </div>
      )}
    </Dialog>
  );
}
