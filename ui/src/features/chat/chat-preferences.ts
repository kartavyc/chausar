import { useSyncExternalStore } from "react";
import { useQuery } from "@tanstack/react-query";
import { useCurrentServer } from "@/engine";
import type { Server } from "@/engine/servers";
import { chatLoginKey } from "./trusted-sites";

const defaults = {
  showSteps: "collapsed",
  actions: "full",
  linkTarget: "default",
} as const;
type Preferences = {
  showSteps: "collapsed" | "expanded";
  actions: "full" | "compact";
  linkTarget: "default" | "private";
};
type Preference = keyof Preferences;
const values: { [K in Preference]: readonly Preferences[K][] } = {
  showSteps: ["collapsed", "expanded"],
  actions: ["full", "compact"],
  linkTarget: ["default", "private"],
};

export async function chatPreferenceScope(
  server: Pick<Server, "url" | "token">,
  shell?: Window["__CHAUSAR__"],
) {
  const key = await chatLoginKey(server, shell);
  return key ? "chausar.chat-preferences.v1." + JSON.stringify([key.server, key.login]) + "." : null;
}

export function readChatPreference<K extends Preference>(scope: string | null, name: K): Preferences[K] {
  try {
    const value = scope ? localStorage.getItem(scope + name) : null;
    return values[name].find((allowed) => allowed === value) ?? defaults[name];
  } catch {
    return defaults[name];
  }
}

const changes = new EventTarget();

export function saveChatPreference<K extends Preference>(
  scope: string | null,
  name: K,
  value: Preferences[K],
) {
  if (!scope || !values[name].includes(value)) return false;
  const key = scope + name;
  try {
    if (value === defaults[name]) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    return false;
  }
  changes.dispatchEvent(new Event(key));
  return true;
}

function subscribe(key: string, onChange: () => void) {
  const onStorage = (event: StorageEvent) => {
    if (event.key === key || event.key === null) onChange();
  };
  changes.addEventListener(key, onChange);
  window.addEventListener("storage", onStorage);
  window.addEventListener("pageshow", onChange);
  return () => {
    changes.removeEventListener(key, onChange);
    window.removeEventListener("storage", onStorage);
    window.removeEventListener("pageshow", onChange);
  };
}

export function useChatPreference<K extends Preference>(name: K) {
  const server = useCurrentServer();
  // Each connection owns a query client. Keep credentials out of query keys and storage.
  const { data: scope = null, isPending } = useQuery({
    queryKey: ["chat-preference-scope"],
    queryFn: () => chatPreferenceScope(server, window.__CHAUSAR__),
  });
  const read = () => readChatPreference(scope, name);
  const value = useSyncExternalStore(
    (onChange) => (scope ? subscribe(scope + name, onChange) : () => {}),
    read,
    () => defaults[name],
  );
  return {
    value,
    read,
    scope,
    ready: !isPending,
    save: (next: Preferences[K]) => saveChatPreference(scope, name, next),
  };
}
