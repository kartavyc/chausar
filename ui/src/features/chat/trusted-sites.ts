import { useSyncExternalStore } from "react";
import { useQuery } from "@tanstack/react-query";
import { useCurrentServer, useWorkspace } from "@/engine";
import { chatLinkDestination } from "./link-destination";

const changes = new EventTarget();

// Some owner logins are indistinguishable in people.me. Partition by the current
// credential without putting that credential in a preference or a query key.
export function useChatLinkScope() {
  const { url, token } = useCurrentServer();
  const workspace = useWorkspace().id;
  const login = useQuery({
    queryKey: ["chat-link-login"],
    queryFn: async () => {
      if (!token || !globalThis.crypto?.subtle) return null;
      const input = new TextEncoder().encode("chausar.chat-link-login.v1\0" + token);
      const hash = await crypto.subtle.digest("SHA-256", input);
      return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
    },
  });
  return login.data
    ? "chausar.chat-link-trust.v1." + JSON.stringify([url, workspace, login.data]) + "."
    : null;
}

function eligible(origin: string) {
  const site = chatLinkDestination(origin);
  return !!site && site.origin === origin && site.review === null;
}

export function isTrustedChatSite(scope: string | null, origin: string) {
  try {
    return !!scope && eligible(origin) && localStorage.getItem(scope + origin) === "1";
  } catch {
    return false;
  }
}

export function setChatSiteTrust(scope: string, origin: string, trusted: boolean) {
  if (!eligible(origin)) return false;
  try {
    // Keep each decision independent. A change for one origin in another
    // window must never restore trust that was just removed here.
    if (trusted) localStorage.setItem(scope + origin, "1");
    else localStorage.removeItem(scope + origin);
  } catch {
    return false;
  }
  changes.dispatchEvent(new Event("change"));
  return true;
}

function subscribe(onChange: () => void) {
  changes.addEventListener("change", onChange);
  window.addEventListener("storage", onChange);
  window.addEventListener("pageshow", onChange);
  return () => {
    changes.removeEventListener("change", onChange);
    window.removeEventListener("storage", onChange);
    window.removeEventListener("pageshow", onChange);
  };
}

export function useTrustedChatSites(scope: string | null): string[] | null {
  const snapshot = useSyncExternalStore(subscribe, () => {
    if (!scope) return null;
    try {
      const sites: string[] = [];
      for (const key of Object.keys(localStorage)) {
        if (!key.startsWith(scope)) continue;
        const origin = key.slice(scope.length);
        if (eligible(origin) && localStorage.getItem(key) === "1") sites.push(origin);
      }
      return JSON.stringify(sites.sort());
    } catch {
      return null;
    }
  });
  return snapshot === null ? null : (JSON.parse(snapshot) as string[]);
}
