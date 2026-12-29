import { engineFetch } from "@/engine/network";
import { useState } from "react";
import { useCurrentServer, useHas, useHasAll, useOp, useStatus } from "@/engine";
import { currentServer, removeServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { LeaveServer } from "./leave-server";
import { confirm } from "@/kit/overlay";

/** Available even when the owner archived the last workspace this device could see. */
export function DeviceSignOut() {
  const server = useCurrentServer();
  const me = useOp("people.me", {}).data;
  const supported = useHas("devices.sign_out");
  const canLeave = useHasAll(["devices.preview_leave_server", "devices.leave_server"]);
  const connected = useStatus().state === "online";
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!me?.device_id || me.role === "owner" || window.__CHAUSAR__?.url === server.url) return null;

  const leave = async (local: boolean) => {
    if (
      !(await confirm({
        title: local ? t("Forget this login?") : t("Sign out of this device?"),
        about: local
          ? t(
              "This removes the saved login here. Ask the owner to remove the device too, so copies of the login stop working.",
            )
          : t("This signs you out of all tabs using this login. Ask the owner for a new code to come back."),
        action: local ? t("Forget login") : t("Sign out"),
      }))
    )
      return;
    if (currentServer(servers.get())?.token !== server.token) return;
    if (!local) {
      setBusy(true);
      // This operation closes all sockets for this identity before replying. The HTTP
      // transport lets us distinguish a confirmed revocation from a connection failure.
      try {
        const response = await engineFetch(server.url, "/api/op/devices.sign_out", {
          method: "POST",
          headers: { "Content-Type": "application/json", Authorization: "Bearer " + server.token },
          credentials: "omit",
          redirect: "error",
          cache: "no-store",
          signal: AbortSignal.timeout(10000),
          body: "{}",
        });
        if (response.status !== 401 && !(response.ok && (await response.json()).ok?.ok === true)) {
          setFailed(true);
          return;
        }
      } catch {
        setFailed(true);
        return;
      } finally {
        setBusy(false);
      }
    }
    if (currentServer(servers.get())?.token === server.token) removeServer(server);
  };

  return (
    <div className="flex flex-wrap items-center gap-2">
      {failed && (
        <p className="w-full text-sm text-fail" role="alert">
          {t("Sign-out was not confirmed. Try again, or forget the login here.")}
        </p>
      )}
      {supported && connected && (
        <Button busy={busy} onClick={() => void leave(false)}>
          {t("Sign out")}
        </Button>
      )}
      {canLeave && connected && <LeaveServer server={server} device={me.device_id} disabled={busy} />}
      {(!supported || !connected || failed) && (
        <Button disabled={busy} onClick={() => void leave(true)}>
          {t("Forget login")}
        </Button>
      )}
    </div>
  );
}
