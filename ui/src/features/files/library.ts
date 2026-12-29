import type { Entry, File, Me } from "@/contracts";
import type { Server } from "@/engine/servers";

export const libraryReads = ["files.list", "files.get", "files.preview"] as const;
export function recentKey(server: Server, workspace: string, me?: Me) {
  if (!me || !workspace || me.agents || (me.workspaces && !me.workspaces.includes(workspace))) return;
  if (me.may && !libraryReads.every((op) => me.may!.includes(op))) return;
  // Even paired owners can be different people. A missing identity is never
  // a shared "owner" slot on a remote computer.
  const reader = me.device_id || (me.host_owner && me.role === "owner" ? "host" : server.login?.key);
  if (!reader) return;
  return (
    "chausar.recentFiles." +
    JSON.stringify([new URL(server.url).origin, server.id, server.login?.key, workspace, me.role, reader])
  );
}

// Only IDs issued by the engine. A damaged preference must never become a
// path, request body or arbitrarily large set of lookups.
const fileId = /^file_[a-f0-9]{32}$/;
const folderTrail = /^[a-f0-9]{32}(?:\.[a-f0-9]{32}){0,7}$/;
export const isLibraryId = (v: unknown): v is string =>
  typeof v === "string" && (fileId.test(v) || folderTrail.test(v));
const limit = 10;
export function recentIds(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return [...new Set(value.slice(0, limit).filter(isLibraryId))];
}

export function remember(ids: string[], id: string) {
  return recentIds([id, ...ids.filter((old) => old.split(".").at(-1) !== id.split(".").at(-1))]);
}

const managed = (path: string) => !/^linked(?:\/|$)/i.test(path);
export const parentOf = (path: string) => path.split("/").slice(0, -1).join("/");

export function visitedFile(file: File, id: string, workspace: string) {
  return file.workspace_id === workspace &&
    file.id === id &&
    fileId.test(id) &&
    file.state === "live" &&
    managed(file.path)
    ? id
    : undefined;
}

// Older engines and some filesystems only supply file identities.
export function visitedFolder(entry?: Entry & { folder_ids?: string[] | null }) {
  if (!entry || entry.kind !== "folder" || entry.linked || !managed(entry.path)) return;
  const ids = entry.folder_ids;
  if (
    !Array.isArray(ids) ||
    ids.length > 8 ||
    ids.length !== entry.path.split("/").length ||
    !ids.every((id) => typeof id === "string" && /^[a-f0-9]{32}$/.test(id))
  )
    return;
  const trail = ids.join(".");
  return folderTrail.test(trail) ? trail : undefined;
}

export type Location = { id: string; path: string; file?: File; trail?: Entry[] };

export function resolver(
  workspace: string,
  get: (id: string) => Promise<File>,
  list: (path: string) => Promise<Entry[]>,
) {
  // Share listings for common parents in this read only.
  const folders = new Map<string, Promise<Entry[]>>();
  function entries(path: string) {
    if (!folders.has(path)) folders.set(path, list(path));
    return folders.get(path)!;
  }
  return async (id: string): Promise<Location | undefined> => {
    if (fileId.test(id)) {
      const file = await get(id);
      if (!visitedFile(file, id, workspace)) return;
      // A file deleted outside the engine can have changed during files.get.
      const rows = await entries(parentOf(file.path));
      const live = rows.find((e) => e.kind === "file" && e.path === file.path && e.file?.id === id)?.file;
      if (!live || !visitedFile(live, id, workspace) || live.path !== file.path) return;
      return { id, path: live.path, file: live };
    }
    if (!folderTrail.test(id)) return;
    const ancestors: Entry[] = [];
    let path = "";
    let trail = "";
    for (const part of id.split(".")) {
      trail = trail ? trail + "." + part : part;
      const matches = (await entries(path)).filter(
        (e) => parentOf(e.path) === path && visitedFolder(e) === trail,
      );
      if (matches.length !== 1) return;
      ancestors.push(matches[0]!);
      path = matches[0]!.path;
    }
    return { id, path, trail: ancestors };
  };
}

// Organising workspace files must not put them in a linked or agent folder.
const ordinary = (path: string) =>
  !/^(?:agents|linked)(?:\/|$)/i.test(path) &&
  path.split("/").every((s) => s && s !== "." && s !== ".." && !/[\\\p{Cc}]/u.test(s));

export function movable(e: Entry) {
  return !e.linked && ordinary(e.path) && (e.kind === "folder" || !!e.file);
}

export function moveTarget(e: Entry, folder: string) {
  if (!movable(e) || (folder && !ordinary(folder)) || parentOf(e.path) === folder) return;
  const key = folder.normalize().toLowerCase();
  const from = e.path.normalize().toLowerCase();
  if (key === from || key.startsWith(from + "/")) return;
  return (folder ? folder + "/" : "") + e.path.split("/").at(-1);
}

const selectedFolder = ({ folder_ids, modified }: Entry) => ({ folder_ids, modified });

export function moveReview(entry: Entry, destination?: Entry) {
  return {
    ...(entry.file
      ? { file_id: entry.file.id, version: entry.file.version }
      : { folder: selectedFolder(entry) }),
    destination: destination && selectedFolder(destination),
  };
}

export function sameEntry(before: Entry, after: Entry) {
  if (!movable(after) || before.path !== after.path || before.kind !== after.kind) return false;
  if (before.kind === "file")
    return (
      !!before.file &&
      before.file.id === after.file?.id &&
      before.file.workspace_id === after.file.workspace_id &&
      before.file.version === after.file.version &&
      before.file.sha256 === after.file.sha256
    );
  return before.folder_ids || after.folder_ids
    ? !!before.folder_ids?.length && before.folder_ids.join(".") === after.folder_ids?.join(".")
    : before.modified === after.modified;
}
