import { privateOrigin } from "@/engine/network";
import type { Server } from "@/engine/servers";

type Desktop = NonNullable<Window["__CHAUSAR__"]>;
const loopback = new Set(["127.0.0.1", "[::1]", "localhost"]);

export function localComputer(s: Server, host: Desktop) {
  return s.url === host.url && s.token === host.token && !s.login;
}

/** Desktop launches used to leave "This computer" at every previous port.
 * Never send today's owner credential to yesterday's listener. A paired
 * loopback device can have the same name, even on a neighbouring port.
 * Names and the device prefix are presentation hints, never authorization. */
export function previousAddress(s: Server, host: Desktop) {
  if (s.login || s.url === host.url || typeof s.token !== "string" || !s.token || !URL.canParse(s.url))
    return false;
  if (s.token === host.token) return true;
  return s.name === "This computer" && !s.token.startsWith("cd_") && loopback.has(new URL(s.url).hostname);
}

function canonical(s: Server) {
  if (s.login || typeof s.token !== "string" || !s.token || !URL.canParse(s.url)) return false;
  const url = new URL(s.url);
  return (
    s.url === url.origin &&
    url.host === s.id &&
    (url.protocol === "https:" || (url.protocol === "http:" && loopback.has(url.hostname)))
  );
}

/** One stable order for switching, shortcuts, search, unread badges and
 * reordering. Never mutate the saved list or probe a connection to sort it. */
export function availableComputers(list: readonly Server[], host: Desktop, privateMode: boolean) {
  const ids = new Set<string>();
  const visible = list.filter((s) => {
    if (!canonical(s) || ids.has(s.id) || (privateMode && !privateOrigin(s.url))) return false;
    if (s.url === host.url ? !localComputer(s, host) : previousAddress(s, host)) return false;
    ids.add(s.id);
    return true;
  });
  return visible.sort((a, b) => Number(localComputer(b, host)) - Number(localComputer(a, host)));
}
