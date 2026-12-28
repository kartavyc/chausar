import { type Server, openServer } from "@/engine/servers";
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
  if (window.__CHAUSAR__ && !server.login) go("/", { replace: true });
  if (!openServer(server))
    toast(t("Could not save this choice. Check storage on this device and try again."));
}
