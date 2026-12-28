import { useState } from "react";
import { useChatPreference } from "@/features/chat/chat-preferences";
import { usePrivateChatLinkSupport } from "@/features/chat/private-link-support";
import { t } from "@/i18n";
import { Field, Select, Switch } from "@/kit";
import { SettingTarget } from "./target";

export function ChatPreferences() {
  const steps = useChatPreference("showSteps");
  const actions = useChatPreference("actions");
  const links = useChatPreference("linkTarget");
  const privateBrowser = usePrivateChatLinkSupport();
  const [failed, setFailed] = useState<string | null>(null);
  const error = (name: string) =>
    failed === name && (
      <p className="text-sm text-fail" role="alert">
        {t("Could not save this choice on this device.")}
      </p>
    );
  return (
    <>
      <p className="text-sm text-fg2">
        {steps.ready && !steps.scope
          ? t("Saving chat choices is unavailable for this login.")
          : t("These choices apply to this login on this device.")}
      </p>
      <SettingTarget name="show-agent-steps">
        <Switch
          label={t("Show agent steps")}
          hint={t("Expand the steps and tool calls in agent replies by default.")}
          checked={steps.value === "expanded"}
          disabled={!steps.scope}
          onChange={(checked) => setFailed(steps.save(checked ? "expanded" : "collapsed") ? null : "steps")}
        />
        {error("steps")}
      </SettingTarget>
      <SettingTarget name="compact-message-actions">
        <Switch
          label={t("Compact message actions")}
          hint={t("Put actions such as Copy and Reply in the message menu.")}
          checked={actions.value === "compact"}
          disabled={!actions.scope}
          onChange={(checked) => setFailed(actions.save(checked ? "compact" : "full") ? null : "actions")}
        />
        {error("actions")}
      </SettingTarget>
      <SettingTarget name="chat-link-target">
        <Field
          label={t("Open external chat links in")}
          hint={
            privateBrowser === undefined
              ? t("Checking whether Chausar private tabs are available.")
              : privateBrowser
                ? t("A Chausar private tab starts without saved sign-ins.")
                : t(
                    "Chausar private tabs require the desktop app on the host computer with private browsing available.",
                  )
          }
        >
          <Select
            className="w-fit max-w-full"
            disabled={!links.scope}
            value={links.value}
            onChange={(value) => {
              if (value === "private" && !privateBrowser) return;
              setFailed(links.save(value) ? null : "links");
            }}
            options={[
              { value: "default", label: t("Default browser") },
              { value: "private", label: t("Chausar private tab"), disabled: !privateBrowser },
            ]}
          />
        </Field>
        {error("links")}
      </SettingTarget>
    </>
  );
}
