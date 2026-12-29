import { previousAddress } from "@/features/agents/computer-list";
import { showComputer } from "@/features/agents/computer-window";
import { type Server, openServer, selectComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { go } from "./router";

// Invitation names and rooms are private. Number logins locally instead.
export function serverLabel(server: Server) {
  return server.login
    ? t("Login {n} · {host}", { n: server.login.number, host: new URL(server.url).host })
    : server.name;
}

// Separate logins open a fresh document. Ordinary desktop switches also
// leave the previous workspace's path and panel behind.
export function chooseServer(server: Server) {
  if (window.__CHAUSAR__ && !server.login) {
    const openHere = () => {
      if (selectComputer(server)) go("/", { replace: true });
      else toast(t("Could not save this choice. Check storage on this device and try again."));
    };
    // Historical addresses are manual choices, never desktop window targets.
    if (previousAddress(server, window.__CHAUSAR__)) openHere();
    else showComputer(server, openHere);
    return;
  }
  if (!openServer(server))
    toast(t("Could not save this choice. Check storage on this device and try again."));
}
