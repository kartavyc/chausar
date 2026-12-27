import { useAction, useHasAll, useOp, usePatch } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Section, Switch } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";

export function IncomingCallSettings() {
  const owner = useOwner() === true;
  const supported = useHasAll(["voice.incoming_call_setting", "voice.configure_incoming_calls"]);
  const setting = useOp(
    "voice.incoming_call_setting",
    {},
    { enabled: owner && supported, topics: ["agent_calls"] },
  );
  const patch = usePatch();
  const save = useAction("voice.configure_incoming_calls", {
    onSuccess: (value) => patch("voice.incoming_call_setting", {}, () => value),
  });
  if (!owner || !supported) return null;
  return (
    <Section title={t("Incoming agent calls")}>
      <SettingTarget name="incoming-agent-calls" className="pt-2">
        {setting.error ? (
          <ErrorNote error={setting.error} onRetry={() => void setting.refetch()} />
        ) : (
          <Switch
            label={t("Allow incoming agent calls")}
            hint={t(
              "Agents in this workspace can request a voice chat on your open Chausar screens. You decide whether to answer and when to turn on your microphone.",
            )}
            disabled={!setting.data || save.isPending}
            checked={setting.data?.enabled === true}
            onChange={(enabled) => save.mutate({ enabled })}
          />
        )}
      </SettingTarget>
    </Section>
  );
}
