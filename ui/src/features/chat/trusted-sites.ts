import { useSyncExternalStore } from "react";
import { useQuery } from "@tanstack/react-query";
import { useCurrentServer, useWorkspace } from "@/engine";
import type { Server } from "@/engine/servers";
import { chatLinkDestination } from "./link-destination";

const changes = new EventTarget();

// Some owner logins are indistinguishable in people.me. Partition by the current
// credential without putting that credential in a preference or a query key.
export async function chatLoginKey(
  { url, token }: Pick<Server, "url" | "token">,
  shell?: Window["__CHAUSAR__"],
) {
  const desktopLoopback =
    shell?.platform === "desktop" && /^http:\/\/127\.0\.0\.1(?::[1-9]\d{0,4})?$/.test(url);
  // Only the shell's own IPv4 HTTP endpoint, with its own login, can move ports.
  const desktopOwner =
    desktopLoopback &&
    shell.chatTrustHome !== undefined &&
    token === shell.token &&
    URL.canParse(shell.url) &&
    new URL(shell.url).origin === url;
  const home = desktopOwner ? shell.chatTrustHome : null;
  if (!token || !globalThis.crypto?.subtle || (desktopOwner && !home?.length)) return null;
  const input = new TextEncoder().encode(
    desktopOwner
      ? "chausar.chat-link-desktop.v2\0" + JSON.stringify([home, token])
      : "chausar.chat-link-login.v1\0" + token,
  );
  const hash = await crypto.subtle.digest("SHA-256", input);
  return {
    server: desktopOwner ? "desktop" : url,
    login: Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join(""),
    desktopLoopback,
  };
}

export async function chatLinkScope(
  server: Pick<Server, "url" | "token">,
  workspace: string,
  shell?: Window["__CHAUSAR__"],
) {
  const key = await chatLoginKey(server, shell);
  if (!key) return null;
  // The old desktop loopback keys cannot tell a shell-managed home from a
  // saved connection to that address. Never reopen a link using those grants.
  const prefix = key.desktopLoopback ? "chausar.chat-link-trust.v2." : "chausar.chat-link-trust.v1.";
  return prefix + JSON.stringify([key.server, workspace, key.login]) + ".";
}

export function useChatLinkScope() {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  // The connection provider owns a separate query client for each server/login.
  return (
    useQuery({
      queryKey: ["chat-link-scope", workspace],
      queryFn: () => chatLinkScope(server, workspace, window.__CHAUSAR__),
    }).data ?? null
  );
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
