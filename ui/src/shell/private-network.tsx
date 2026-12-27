import { useState } from "react";
import { setPrivateOnly, usePrivateOnly } from "@/engine/network";
import { t } from "@/i18n";
import { Switch, confirm } from "@/kit";

export function PrivateNetwork() {
  const enabled = usePrivateOnly();
  const [failed, setFailed] = useState(false);
  if (!window.__CHAUSAR__) return null;
  const change = async (next: boolean) => {
    const yes = await confirm(
      next
        ? {
            title: t("Use private addresses only?"),
            about: t(
              "All desktop windows will disconnect from public addresses and server names. Unfinished transfers may stop. Your saved logins stay here.",
            ),
            action: t("Use private addresses"),
          }
        : {
            title: t("Allow public addresses again?"),
            about: t(
              "All desktop windows can use public addresses and server names again. An open window may reconnect with its saved login.",
            ),
            action: t("Allow public addresses"),
          },
    );
    if (yes) setFailed(!setPrivateOnly(next));
  };
  return (
    <div className="space-y-2">
      <Switch
        checked={enabled}
        label={t("Private addresses only")}
        hint={t(
          "Connect this desktop only to this computer or a private IP address over HTTPS. This includes invitations and retries. It does not limit connections made by the server.",
        )}
        onChange={(next) => void change(next)}
      />
      {failed && (
        <p role="alert" className="text-fail">
          {t("Could not save this choice. Check storage on this device and try again.")}
        </p>
      )}
    </div>
  );
}
