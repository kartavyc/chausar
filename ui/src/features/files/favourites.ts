import type { Me } from "@/contracts";
import type { Server } from "@/engine/servers";
import { isLibraryId } from "./library";

export type Favourite = { workspace: string; id: string; agent?: string };
export type Preferences = { items: Favourite[]; collapsed: string[] };

// Every expanded row can require live reads, including a listing per ancestor.
// Bound the whole login, not each workspace independently.
export const favouriteLimit = 24;
const workspaceId = /^ws_[a-f0-9]{32}$/;
const agentId = /^agt_[a-f0-9]{32}$/;

export async function preferenceKey(server: Server, me: Me) {
  if (!server.token || (!me.device_id && !(me.host_owner && me.role === "owner"))) return;
  // A recycled address or a replacement login must not inherit the old list.
  const input = JSON.stringify([
    "file-library-v1",
    new URL(server.url).origin,
    server.id,
    server.login?.key,
    server.token,
    me.role,
    me.device_id,
    !!me.host_owner,
  ]);
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(input));
  return (
    "chausar.library." + Array.from(new Uint8Array(hash), (v) => v.toString(16).padStart(2, "0")).join("")
  );
}

export function sameFavourite(a: Favourite, b: Favourite) {
  return (
    a.workspace === b.workspace && a.agent === b.agent && a.id.split(".").at(-1) === b.id.split(".").at(-1)
  );
}

export function preferences(value: Partial<Preferences>): Preferences {
  const items: Favourite[] = [];
  if (Array.isArray(value.items)) {
    for (const item of value.items.slice(0, favouriteLimit)) {
      if (
        !item ||
        typeof item.workspace !== "string" ||
        !workspaceId.test(item.workspace) ||
        !isLibraryId(item.id) ||
        (item.agent !== undefined && (typeof item.agent !== "string" || !agentId.test(item.agent)))
      )
        continue;
      const { workspace, id, agent } = item;
      if (!items.some((f) => sameFavourite(f, item))) items.push({ workspace, id, agent });
    }
  }
  const collapsed = Array.isArray(value.collapsed)
    ? [
        ...new Set(
          value.collapsed.slice(0, favouriteLimit).filter((ws) => items.some((f) => f.workspace === ws)),
        ),
      ]
    : [];
  return { items, collapsed };
}

// A successful move gives us the destination's reviewed identities. No need
// to search other directories or remember even one component of the name.
export function movedFolder(value: Preferences, workspace: string, from: string, parent: string) {
  const to = [parent, from.split(".").at(-1)].filter(Boolean).join(".");
  return preferences({
    ...value,
    items: value.items.map((f) => {
      if (f.workspace !== workspace || (f.id !== from && !f.id.startsWith(from + "."))) return f;
      const id = to + f.id.slice(from.length);
      return isLibraryId(id) ? { ...f, id } : f;
    }),
  });
}
