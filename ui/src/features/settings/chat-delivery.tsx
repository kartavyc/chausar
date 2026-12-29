import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Section, Switch, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";

const read = "messages.delivery_default";
const write = "messages.set_delivery_default";

export function ChatDeliverySetting() {
  const owner = useOwner();
  const available = useHasAll([read, write]);
  const query = useOp(read, {}, { enabled: available && !!owner, topics: ["settings"] });
  const save = useAction(write, { quiet: true, onSuccess: () => query.refetch() });
  const current = query.data;
  const error = save.error ?? query.error;
  if (!owner || !available) return null;
  return (
    <Section title={t("Messages while an agent is working")}>
      {current && (
        <Switch
          label={t("Let agents read new messages right away")}
          hint={t(
            "Applies to all workspaces on this server. If an agent is set to wait or can’t take changes, your message waits for the next reply. You can choose when you send.",
          )}
          checked={current.join}
          disabled={!!error || save.isPending || query.isFetching}
          onChange={(join) => save.mutate({ join, revision: current.revision })}
        />
      )}
      {error ? (
        <ErrorNote
          error={error}
          onRetry={() => {
            save.reset();
            void query.refetch();
          }}
        />
      ) : (
        !current && <Waiting rows={1} />
      )}
    </Section>
  );
}
