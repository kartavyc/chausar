import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Section, Switch, confirm } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";

export function Experiments() {
  const owner = useOwner();
  const supported = useHasAll(["servers.experiments", "servers.set_experiments"]);
  const query = useOp("servers.experiments", {}, { enabled: !!owner && supported, topics: ["settings"] });
  const save = useAction("servers.set_experiments");
  if (!owner || !supported) return null;
  return (
    <SettingTarget name="experiments">
      <Section title={t("Experimental features")}>
        <p className="mb-3 text-fg2">
          {t("Changes apply to every workspace on the server you are using now.")}
        </p>
        <Load query={query}>
          {(state) => (
            <Switch
              label={t("Background chat summaries")}
              hint={t(
                "After a minute of inactivity, prepare a summary for the next reply. This uses each workspace’s summary timing and only works in one-to-one text chats where the AI does not keep a session.",
              )}
              checked={state.background_summaries}
              disabled={save.isPending || query.isFetching}
              onChange={async (enabled) => {
                if (
                  enabled &&
                  !(await confirm({
                    title: t("Allow AI charges for background summaries?"),
                    about: t(
                      "In every workspace on this server, each eligible reply to you can send older messages and the previous summary to the same AI once. You may be charged even if you never return to the chat. Turning this off stops future requests. Requests already sent may still cost money.",
                    ),
                    action: t("Allow charges and turn on"),
                  }))
                )
                  return;
                save.mutate(
                  { previous: state.revision, background_summaries: enabled, allow_ai_costs: enabled },
                  { onSettled: () => void query.refetch() },
                );
              }}
            />
          )}
        </Load>
        <p className="mt-2 text-sm text-mute">
          {t("Summaries can use AI credits. Your original messages stay in the chat.")}
        </p>
      </Section>
    </SettingTarget>
  );
}
