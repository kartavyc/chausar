import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Load, Switch } from "@/kit";
import { useOwner } from "@/shell/role";

const key = "browser.memory";

export function BrowsingMemory() {
  const owner = useOwner();
  const supported = useHasAll([
    "settings.get",
    "settings.set",
    "browser.history",
    "browser.steps",
    "browser.snapshot",
  ]);
  const query = useOp("settings.get", { key }, { enabled: owner === true && supported });
  const save = useAction("settings.set");
  if (!owner || !supported) return null;
  return (
    <div className="mb-6">
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query} rows={1}>
          {(value) => (
            <Switch
              label={t("Browsing memory")}
              hint={t(
                "Agents on this server can recall up to five domain names they opened in the past week, within the same chat and browser profile. Turning this off resets recall and keeps browser history.",
              )}
              checked={value === true}
              disabled={save.isPending || query.isFetching}
              onChange={(value) => save.mutate({ key, value }, { onSettled: () => query.refetch() })}
            />
          )}
        </Load>
      )}
    </div>
  );
}
